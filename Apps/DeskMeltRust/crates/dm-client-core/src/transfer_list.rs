//! The file transfers a window shows, one row each (G-83 G, 2026-12-07): the port of the Swift `TransferList`
//! (`Packages/DeskMeltKit/Sources/DMClient/TransferList.swift`, the Mac's `RemoteContentView` and the iPad's
//! `RemoteSurface`), shared by the Windows viewer and Android. A transfer's row is replaced by its next report; a row that
//! has ended stays for `FINAL_DISPLAY`. Rows are ordered sending or receiving first, then those waiting in the queue, then
//! those that ended, each group in the order the rows were made; `VISIBLE_COUNT` rows are drawn and the rest summarized.
//!
//! Time comes in as `Instant`s so that the caller owns the timer (a window timer on Windows, a delayed refresh on Android)
//! and the tests need none.

use std::time::{Duration, Instant};

use crate::transfers::TransferUpdate;

// parity: P-transfer-list
/// How many rows are drawn; the rest are summarized (Swift `TransferList.visibleCount`).
pub const VISIBLE_COUNT: usize = 3;
/// How long the row of a transfer that ended stays (Swift `finalDisplayDuration`).
pub const FINAL_DISPLAY: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// A number of the row's own: a report without a transfer id (a send that failed at once) is a row of its own.
    pub id: u64,
    pub update: TransferUpdate,
    /// When the row goes: set once the transfer has ended.
    pub hides_at: Option<Instant>,
}

#[derive(Clone, Debug, Default)]
pub struct TransferList {
    entries: Vec<Entry>,
    next_id: u64,
}

impl TransferList {
    /// Shows `update` in the row of its transfer (a new row for a new transfer). Reports with transfer id 0 are failures
    /// that never became transfers: each gets a row of its own.
    pub fn show(&mut self, update: TransferUpdate, now: Instant) {
        let hides_at = update.is_final().then(|| now + FINAL_DISPLAY);
        let existing = (update.transfer_id != 0).then(|| self.entries.iter_mut().find(|entry| entry.update.transfer_id == update.transfer_id)).flatten();
        match existing {
            Some(entry) => {
                entry.update = update;
                entry.hides_at = hides_at;
            }
            None => {
                self.entries.push(Entry { id: self.next_id, update, hides_at });
                self.next_id += 1;
            }
        }
    }

    /// Takes out the rows whose time is up. True when one went.
    pub fn remove_expired(&mut self, now: Instant) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.hides_at.is_none_or(|at| at > now));
        self.entries.len() != before
    }

    /// When the next row goes (for the caller's timer); `None` while no transfer has ended.
    pub fn next_expiry(&self) -> Option<Instant> {
        self.entries.iter().filter_map(|entry| entry.hides_at).min()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// The rows in the order they are drawn in.
    pub fn ordered(&self) -> Vec<&Entry> {
        let mut ordered: Vec<&Entry> = self.entries.iter().collect();
        // A stable sort: the order the rows were made in within each group.
        ordered.sort_by_key(|entry| entry.update.phase.sort_rank());
        ordered
    }

    /// The rows that are drawn.
    pub fn visible(&self) -> Vec<&Entry> {
        self.ordered().into_iter().take(VISIBLE_COUNT).collect()
    }

    /// The rows summarized in one ("N more transfers").
    pub fn hidden(&self) -> Vec<&Entry> {
        self.ordered().into_iter().skip(VISIBLE_COUNT).collect()
    }

    /// The transfers that "Cancel All" of the summary stops: the hidden ones that have not ended.
    pub fn hidden_to_cancel(&self) -> Vec<u32> {
        self.hidden().into_iter().filter(|entry| !entry.update.is_final() && entry.update.transfer_id != 0).map(|entry| entry.update.transfer_id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transfers::{Direction, Phase};
    use dm_protocol::FileTransferOutcome;

    fn update(id: u32, phase: Phase) -> TransferUpdate {
        TransferUpdate { transfer_id: id, stream_id: 1, direction: Direction::Sending, name: format!("f{id}"), item_count: 1, total_bytes: 100, done_bytes: 0, phase }
    }

    fn ids(entries: Vec<&Entry>) -> Vec<u32> {
        entries.iter().map(|entry| entry.update.transfer_id).collect()
    }

    #[test]
    fn a_transfer_is_one_row_that_follows_its_reports_and_goes_after_it_ended() {
        let start = Instant::now();
        let mut list = TransferList::default();
        list.show(update(1, Phase::Waiting), start);
        list.show(update(1, Phase::Transferring), start);
        assert_eq!(ids(list.ordered()), [1]);
        assert_eq!(list.next_expiry(), None, "nothing goes while it runs");
        list.show(update(1, Phase::Finished(FileTransferOutcome::Received {})), start);
        assert_eq!(list.next_expiry(), Some(start + FINAL_DISPLAY));
        assert!(!list.remove_expired(start + FINAL_DISPLAY - Duration::from_millis(1)));
        assert!(list.remove_expired(start + FINAL_DISPLAY));
        assert!(list.is_empty());
    }

    #[test]
    fn rows_are_ordered_under_way_queued_ended_in_the_order_they_were_made() {
        let now = Instant::now();
        let mut list = TransferList::default();
        list.show(update(1, Phase::Finished(FileTransferOutcome::Dropped {})), now);
        list.show(update(2, Phase::Queued), now);
        list.show(update(3, Phase::Transferring), now);
        list.show(update(4, Phase::Queued), now);
        list.show(update(5, Phase::Waiting), now);
        assert_eq!(ids(list.ordered()), [3, 5, 2, 4, 1]);
        assert_eq!(ids(list.visible()), [3, 5, 2]);
        assert_eq!(ids(list.hidden()), [4, 1]);
        assert_eq!(list.hidden_to_cancel(), [4], "an ended transfer has nothing to cancel");
    }

    #[test]
    fn failures_without_a_transfer_each_get_a_row() {
        let now = Instant::now();
        let mut list = TransferList::default();
        list.show(TransferUpdate::failed(1, "a".into(), 1, "no".into()), now);
        list.show(TransferUpdate::failed(1, "b".into(), 1, "no".into()), now);
        assert_eq!(list.ordered().len(), 2);
        assert!(list.hidden_to_cancel().is_empty());
        list.clear();
        assert!(list.is_empty());
    }

    #[test]
    fn a_report_after_the_end_restarts_or_stops_the_wait() {
        let start = Instant::now();
        let mut list = TransferList::default();
        list.show(update(1, Phase::Finished(FileTransferOutcome::Cancelled {})), start);
        let later = start + Duration::from_secs(3);
        list.show(update(1, Phase::Finished(FileTransferOutcome::Cancelled {})), later);
        assert_eq!(list.next_expiry(), Some(later + FINAL_DISPLAY));
    }
}
