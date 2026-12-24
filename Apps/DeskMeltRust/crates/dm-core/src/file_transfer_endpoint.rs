//! One end of the file transfers of a connection, sending and receiving alike (`DMFileTransfer/FileTransferEndpoint.swift`;
//! G-83 H). The Mac server and the Mac and iPad clients use the one Swift class; the Windows server, the Windows client,
//! Android and the MCP helper use this one. What differs is `Configuration` (the IDs this side makes, how many offers it
//! has out at once, whether it checks free space) and what the owner does with an `Action`.
//!
//! No I/O besides the files (read to send, written to receive) and no thread, queue or clock of its own: every call gets
//! `now` (any monotonic clock, in seconds) and what is to be done comes back as `Action`s from `take_actions`, in order.
//! `T` is the owner's mark on a transfer: what a dropped file belongs to, which picture was asked for, which drag.
//!
//! Sending: `offer` queues the files (the next waits behind earlier ones, as many as `max_outgoing` are offered at once),
//! the peer's `handle`d answer starts them and `pump` hands out the chunks the peer's acknowledgements allow.
//! Receiving: `handle` gives an `OfferFiles` back to the owner, who chooses a place and a mark and calls `accept` (or
//! `refuse`); the chunks go to `receive`; when all the data is in the owner gets `Action::Received`, does what the files are
//! for and calls `finish_receiving`. **The transfer counts towards `max_incoming` until then** (Swift does too).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use dm_protocol::{ControlMessage, FileItem, FileOffer, FilePacket, FilePurpose, FileTransferOutcome};

use crate::transfer::{Failure, Manifest, Receiver, Rules, Sender, validate};
use crate::transfer_room::has_room;

/// Progress is reported at most this often, apart from the first and the last report of a transfer.
pub const UPDATE_INTERVAL: f64 = 0.1;
/// Mac's `FileTransferEndpoint.maxIncomingTransfers`: a buggy or malicious peer cannot flood the staging folder.
pub const MAX_INCOMING_TRANSFERS: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    #[default]
    Sending,
    Receiving,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Behind earlier sends; the peer has not been told yet.
    Queued,
    /// Offered; the peer has not answered.
    Waiting,
    Transferring,
    Finished(FileTransferOutcome),
    Failed(String),
}

impl Phase {
    /// Display priority matching Mac's `TransferList.ordered`: active transfers first, then queued, then final.
    pub fn sort_rank(&self) -> u8 {
        match self {
            Self::Waiting | Self::Transferring => 0,
            Self::Queued => 1,
            Self::Finished(_) | Self::Failed(_) => 2,
        }
    }
}

/// What the user sees of a transfer (Swift's `FileTransferUpdate`).
#[derive(Clone, Debug, PartialEq)]
pub struct FileTransferUpdate {
    /// 0 for a failure that never became a transfer.
    pub transfer_id: u32,
    pub direction: Direction,
    pub purpose: FilePurpose,
    /// The name of the first top-level item.
    pub name: String,
    pub item_count: usize,
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub phase: Phase,
}

impl FileTransferUpdate {
    pub fn fraction(&self) -> f64 {
        if self.total_bytes == 0 { 1.0 } else { (self.done_bytes as f64 / self.total_bytes as f64).min(1.0) }
    }

    pub fn is_final(&self) -> bool {
        matches!(self.phase, Phase::Finished(_) | Phase::Failed(_))
    }

    /// The top-level name of the first item, shown in transfer badges.
    pub fn first_item_name(items: &[FileItem]) -> String {
        items.first().and_then(|item| item.relative_path.split('/').next()).unwrap_or_default().to_string()
    }
}

/// Why this side refused an offer or ended a transfer; `Configuration::reasons` turns it into the text the peer gets (the
/// server's language rule: the sentences a server writes are in the server's language).
#[derive(Clone, Debug, PartialEq)]
pub enum Reason {
    /// An ID from this side's own range, or one already in use.
    InvalidTransfer,
    TooManyTransfers,
    NoSpace,
    /// The offer is not safe or does not add up.
    InvalidFiles(Failure),
    /// The place for the files cannot be made.
    CannotStage,
    /// Writing a chunk failed.
    TransferFailed(Failure),
}

/// The reasons in English, as the clients say them.
pub fn english_reason(reason: &Reason) -> String {
    match reason {
        Reason::InvalidTransfer => "Invalid transfer".into(),
        Reason::TooManyTransfers => "Too many transfers".into(),
        Reason::NoSpace => "Not enough space".into(),
        Reason::InvalidFiles(failure) | Reason::TransferFailed(failure) => failure.to_string(),
        Reason::CannotStage => "Cannot stage the files".into(),
    }
}

fn no_free_space(_: &Path) -> Option<u64> {
    None
}

/// What differs between the ends (Swift's `Configuration`).
#[derive(Clone)]
pub struct Configuration {
    /// The IDs of the transfers this side offers (`dm_protocol::files::CLIENT_IDS` or `SERVER_IDS`); an offer from the
    /// peer with one of these is refused.
    pub ids: RangeInclusive<u32>,
    /// Offers that may be out at once; the rest wait in a queue the user can see and cancel.
    pub max_outgoing: usize,
    pub max_incoming: usize,
    /// Chunks `pump` hands out at once, so that one transfer does not hold the connection's thread for long; `None`: all
    /// that the peer's window allows.
    pub packets_per_pump: Option<usize>,
    pub rules: Rules,
    /// The free bytes of the volume that holds a folder (which exists), or `None` where this side cannot tell.
    pub free_bytes: fn(&Path) -> Option<u64>,
    pub reasons: fn(&Reason) -> String,
}

impl Configuration {
    /// The client's defaults: one offer out at a time, chunks handed out 32 at a time (`pump` again while it says more).
    pub fn new(ids: RangeInclusive<u32>) -> Self {
        Self {
            ids,
            max_outgoing: 1,
            max_incoming: MAX_INCOMING_TRANSFERS,
            packets_per_pump: Some(32),
            rules: Rules::for_this_machine(),
            free_bytes: no_free_space,
            reasons: english_reason,
        }
    }
}

/// What the owner is to do, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Action<T> {
    Send(ControlMessage),
    Packet(FilePacket),
    /// Progress, or the end, of a transfer (thinned to `UPDATE_INTERVAL`; the first and the last are always there).
    Update { tag: T, update: FileTransferUpdate },
    /// All the data of an incoming transfer is in: do what the files are for, then `finish_receiving`. `paths` is the path of
    /// each item of the offer, by index (a folder and everything in it); `top_level` only the offer's top-level items, in the
    /// order they were offered, which is what is moved or dropped somewhere (moving a folder moves what is in it); `root` is
    /// the place they were staged in (the owner's from now on).
    Received { transfer_id: u32, tag: T, offer: FileOffer, root: PathBuf, paths: Vec<PathBuf>, top_level: Vec<PathBuf> },
    /// The end of a transfer, once, in either direction, so that whoever waits for it is always released. `outcome` is
    /// `Ok` with what the peer or the owner said, `Err` with the reason when it failed or was cancelled on this side.
    Ended { transfer_id: u32, tag: T, direction: Direction, outcome: Result<FileTransferOutcome, String> },
}

/// What `handle` did with a message.
#[derive(Clone, Debug, PartialEq)]
pub enum Handled {
    /// The peer offers files: the owner chooses a mark and a place and calls `accept`, or `refuse`.
    Offer(FileOffer),
    /// A transfer message, dealt with.
    Done,
    /// Not a transfer message.
    NotMine,
}

struct Outgoing<T> {
    update: FileTransferUpdate,
    purpose: FilePurpose,
    manifest: Manifest,
    sender: Option<Sender>,
    tag: T,
    /// The offer has gone to the peer (false while the transfer waits in the queue).
    is_offered: bool,
}

struct Incoming<T> {
    receiver: Receiver,
    update: FileTransferUpdate,
    tag: T,
    /// All the data is in and the owner is doing what the files are for.
    is_delivering: bool,
}

pub struct FileTransferEndpoint<T> {
    configuration: Configuration,
    next_id: u32,
    outgoing: BTreeMap<u32, Outgoing<T>>,
    /// IDs not offered yet, in the order they were made.
    queue: VecDeque<u32>,
    incoming: HashMap<u32, Incoming<T>>,
    last_report: HashMap<u32, f64>,
    actions: Vec<Action<T>>,
}

impl<T: Clone> FileTransferEndpoint<T> {
    pub fn new(configuration: Configuration) -> Self {
        Self {
            next_id: *configuration.ids.start(),
            configuration,
            outgoing: BTreeMap::new(),
            queue: VecDeque::new(),
            incoming: HashMap::new(),
            last_report: HashMap::new(),
            actions: Vec::new(),
        }
    }

    /// Takes what is to be done, in order.
    pub fn take_actions(&mut self) -> Vec<Action<T>> {
        std::mem::take(&mut self.actions)
    }

    /// No transfer in either direction.
    pub fn is_empty(&self) -> bool {
        self.outgoing.is_empty() && self.incoming.is_empty()
    }

    /// The bytes written so far and the size of an incoming transfer, for a log line.
    pub fn incoming_progress(&self, transfer_id: u32) -> Option<(u64, u64)> {
        let incoming = self.incoming.get(&transfer_id)?;
        Some((incoming.receiver.received_bytes(), incoming.receiver.offer().total_bytes))
    }

    fn allocate_id(&mut self) -> u32 {
        let range = self.configuration.ids.clone();
        while self.outgoing.contains_key(&self.next_id) {
            self.next_id = if self.next_id == *range.end() { *range.start() } else { self.next_id + 1 };
        }
        let id = self.next_id;
        self.next_id = if id == *range.end() { *range.start() } else { id + 1 };
        id
    }

    // MARK: Sending

    /// Queues `paths` for the peer under `purpose`; the first goes out at once. Returns the transfer ID, or `None` when
    /// there is nothing to offer (the files cannot be read): that is reported as a failed update with ID 0.
    pub fn offer(&mut self, paths: &[PathBuf], purpose: FilePurpose, tag: T, now: f64) -> Option<u32> {
        let manifest = match Manifest::build(paths) {
            Ok(manifest) => manifest,
            Err(error) => {
                let name = paths.first().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                let update = FileTransferUpdate {
                    transfer_id: 0,
                    direction: Direction::Sending,
                    purpose,
                    name,
                    item_count: paths.len(),
                    total_bytes: 0,
                    done_bytes: 0,
                    phase: Phase::Failed(error.to_string()),
                };
                self.actions.push(Action::Update { tag, update });
                return None;
            }
        };
        let id = self.allocate_id();
        let update = FileTransferUpdate {
            transfer_id: id,
            direction: Direction::Sending,
            purpose: purpose.clone(),
            name: FileTransferUpdate::first_item_name(&manifest.items),
            item_count: manifest.items.len(),
            total_bytes: manifest.total_bytes,
            done_bytes: 0,
            phase: Phase::Queued,
        };
        self.outgoing.insert(id, Outgoing { update: update.clone(), purpose, manifest, sender: None, tag: tag.clone(), is_offered: false });
        self.queue.push_back(id);
        self.report(tag, update, now, true);
        self.offer_next(now);
        Some(id)
    }

    fn offer_next(&mut self, now: f64) {
        while self.outgoing.values().filter(|transfer| transfer.is_offered).count() < self.configuration.max_outgoing {
            let Some(id) = self.queue.pop_front() else { return };
            let Some(transfer) = self.outgoing.get_mut(&id) else { continue };
            transfer.is_offered = true;
            transfer.update.phase = Phase::Waiting;
            let offer = FileOffer {
                transfer_id: id,
                items: transfer.manifest.items.clone(),
                total_bytes: transfer.manifest.total_bytes,
                purpose: transfer.purpose.clone(),
            };
            let (tag, update) = (transfer.tag.clone(), transfer.update.clone());
            self.report(tag, update, now, true);
            self.actions.push(Action::Send(ControlMessage::OfferFiles { value: offer }));
        }
    }

    /// The peer accepted or refused the offer.
    fn answered(&mut self, id: u32, is_accepted: bool, reason: Option<String>, now: f64) {
        let Some(transfer) = self.outgoing.get_mut(&id) else { return };
        // Only an offer the peer was sent and has not answered yet: an answer for one still queued here, or a second answer
        // (a transfer of nothing has no sender), is not taken.
        if !transfer.is_offered || transfer.update.phase != Phase::Waiting || transfer.sender.is_some() {
            return;
        }
        if !is_accepted {
            let reason = reason.unwrap_or_else(|| "Refused".into());
            self.finish_outgoing(id, Phase::Failed(reason.clone()), Err(reason), now);
            return;
        }
        transfer.update.phase = Phase::Transferring;
        let (tag, update) = (transfer.tag.clone(), transfer.update.clone());
        // Nothing to send: the receiver finishes by itself.
        if transfer.manifest.total_bytes > 0 {
            transfer.sender = Some(Sender::new(id, transfer.manifest.clone()));
        }
        self.report(tag, update, now, true);
    }

    /// The peer has `bytes` of the transfer.
    fn acknowledged(&mut self, id: u32, bytes: u64, now: f64) {
        let Some(transfer) = self.outgoing.get_mut(&id) else { return };
        let Some(sender) = transfer.sender.as_mut() else { return };
        sender.acknowledge(bytes, now);
        transfer.update.done_bytes = sender.acknowledged_bytes();
        let (tag, update) = (transfer.tag.clone(), transfer.update.clone());
        self.report(tag, update, now, false);
    }

    /// The peer is done with the transfer.
    fn ended(&mut self, id: u32, outcome: FileTransferOutcome, now: f64) {
        let Some(transfer) = self.outgoing.remove(&id) else { return };
        let mut update = transfer.update;
        match &outcome {
            FileTransferOutcome::Failed { reason } => update.phase = Phase::Failed(reason.clone()),
            outcome => {
                update.done_bytes = update.total_bytes;
                update.phase = Phase::Finished(outcome.clone());
            }
        }
        self.report(transfer.tag.clone(), update, now, true);
        self.actions.push(Action::Ended { transfer_id: id, tag: transfer.tag, direction: Direction::Sending, outcome: Ok(outcome) });
        self.offer_next(now);
    }

    /// Removes an outgoing transfer that ended on this side (refused, cancelled, failed) and reports it.
    fn finish_outgoing(&mut self, id: u32, phase: Phase, outcome: Result<FileTransferOutcome, String>, now: f64) {
        let Some(transfer) = self.outgoing.remove(&id) else { return };
        self.queue.retain(|queued| *queued != id);
        let mut update = transfer.update;
        update.phase = phase;
        self.report(transfer.tag.clone(), update, now, true);
        self.actions.push(Action::Ended { transfer_id: id, tag: transfer.tag, direction: Direction::Sending, outcome });
        self.offer_next(now);
    }

    /// Hands out the chunks the peer's window allows. True when more could go out right away (`packets_per_pump` ran out):
    /// call again.
    pub fn pump(&mut self, now: f64) -> bool {
        let mut budget = self.configuration.packets_per_pump.unwrap_or(usize::MAX);
        let mut has_more = false;
        let mut failed = Vec::new();
        for (&id, transfer) in &mut self.outgoing {
            let Some(sender) = transfer.sender.as_mut() else { continue };
            while sender.can_send() {
                if budget == 0 {
                    has_more = true;
                    break;
                }
                match sender.next_packet(now) {
                    Ok(packet) => {
                        budget -= 1;
                        self.actions.push(Action::Packet(packet));
                    }
                    Err(error) => {
                        failed.push((id, error.to_string()));
                        break;
                    }
                }
            }
            if has_more {
                break;
            }
        }
        for (id, reason) in failed {
            // A transfer that cannot go on (a file changed while it was being sent): the peer is told, and the user too.
            self.actions.push(Action::Send(ControlMessage::CancelFileTransfer { transfer_id: id }));
            self.finish_outgoing(id, Phase::Failed(reason.clone()), Err(reason), now);
        }
        has_more
    }

    // MARK: Receiving

    /// The owner takes an offer `handle` gave back: it is checked in this order (as Swift's `accept`): the ID, how many are
    /// being received, the offer itself, the place and the free space there. The peer is answered either way. `root` is made
    /// here, and is the place of this transfer only. A transfer with nothing to send (only empty files and folders) is
    /// complete at once: the peer sends no chunks for it.
    pub fn accept(&mut self, offer: FileOffer, tag: T, root: &Path, now: f64) {
        let id = offer.transfer_id;
        if self.configuration.ids.contains(&id) || self.incoming.contains_key(&id) {
            return self.refuse_for(&offer, tag, &Reason::InvalidTransfer);
        }
        if self.incoming.len() >= self.configuration.max_incoming {
            return self.refuse_for(&offer, tag, &Reason::TooManyTransfers);
        }
        // The offer is checked (names, sizes adding up to `total_bytes`) before its claimed size is used for anything.
        if let Err(error) = validate(&offer) {
            return self.refuse_for(&offer, tag, &Reason::InvalidFiles(error));
        }
        if fs::create_dir_all(root).is_err() {
            return self.refuse_for(&offer, tag, &Reason::CannotStage);
        }
        if !has_room(offer.total_bytes, (self.configuration.free_bytes)(root)) {
            let _ = fs::remove_dir_all(root);
            return self.refuse_for(&offer, tag, &Reason::NoSpace);
        }
        let receiver = match Receiver::new(offer.clone(), root, self.configuration.rules) {
            Ok(receiver) => receiver,
            Err(error) => {
                let _ = fs::remove_dir_all(root);
                return self.refuse_for(&offer, tag, &Reason::InvalidFiles(error));
            }
        };
        self.actions.push(Action::Send(ControlMessage::FileOfferAnswer { transfer_id: id, is_accepted: true, reason: None }));
        let is_complete = receiver.is_complete();
        let update = FileTransferUpdate {
            transfer_id: id,
            direction: Direction::Receiving,
            purpose: offer.purpose.clone(),
            name: FileTransferUpdate::first_item_name(&offer.items),
            item_count: offer.items.len(),
            total_bytes: offer.total_bytes,
            done_bytes: 0,
            phase: Phase::Transferring,
        };
        if !is_complete {
            self.report(tag.clone(), update.clone(), now, true);
        }
        self.incoming.insert(id, Incoming { receiver, update, tag, is_delivering: false });
        if is_complete {
            self.received(id);
        }
    }

    /// The owner refuses an offer `handle` gave back (a check of its own, such as a picture that is not one).
    pub fn refuse(&mut self, offer: &FileOffer, tag: T, reason: String) {
        self.refuse_with(offer, tag, reason);
    }

    fn refuse_for(&mut self, offer: &FileOffer, tag: T, reason: &Reason) {
        let reason = (self.configuration.reasons)(reason);
        self.refuse_with(offer, tag, reason);
    }

    fn refuse_with(&mut self, offer: &FileOffer, tag: T, reason: String) {
        let id = offer.transfer_id;
        self.actions.push(Action::Send(ControlMessage::FileOfferAnswer { transfer_id: id, is_accepted: false, reason: Some(reason.clone()) }));
        let update = FileTransferUpdate {
            transfer_id: id,
            direction: Direction::Receiving,
            purpose: offer.purpose.clone(),
            name: FileTransferUpdate::first_item_name(&offer.items),
            item_count: offer.items.len(),
            total_bytes: offer.total_bytes,
            done_bytes: 0,
            phase: Phase::Failed(reason.clone()),
        };
        self.actions.push(Action::Update { tag: tag.clone(), update });
        self.actions.push(Action::Ended { transfer_id: id, tag, direction: Direction::Receiving, outcome: Err(reason) });
    }

    /// A chunk of an incoming transfer.
    pub fn receive(&mut self, packet: &FilePacket, now: f64) {
        let id = packet.transfer_id;
        let Some(incoming) = self.incoming.get_mut(&id) else { return };
        if incoming.is_delivering {
            return;
        }
        match incoming.receiver.receive(packet) {
            Ok(is_acknowledgement_due) => {
                let received_bytes = incoming.receiver.received_bytes();
                let is_complete = incoming.receiver.is_complete();
                incoming.update.done_bytes = received_bytes;
                let (tag, update) = (incoming.tag.clone(), incoming.update.clone());
                if is_acknowledgement_due {
                    self.actions.push(Action::Send(ControlMessage::FileAck { transfer_id: id, received_bytes }));
                }
                if is_complete {
                    self.received(id);
                } else {
                    self.report(tag, update, now, false);
                }
            }
            Err(error) => {
                let Some(mut failed) = self.incoming.remove(&id) else { return };
                failed.receiver.abort();
                let reason = (self.configuration.reasons)(&Reason::TransferFailed(error));
                self.actions.push(Action::Send(ControlMessage::FileTransferEnded {
                    transfer_id: id,
                    outcome: FileTransferOutcome::Failed { reason: reason.clone() },
                }));
                self.last_report.remove(&id);
                failed.update.phase = Phase::Failed(reason.clone());
                self.actions.push(Action::Update { tag: failed.tag.clone(), update: failed.update });
                self.actions.push(Action::Ended { transfer_id: id, tag: failed.tag, direction: Direction::Receiving, outcome: Err(reason) });
            }
        }
    }

    /// All the data is in: the owner is to do what the files are for. The transfer stays (and counts) until
    /// `finish_receiving`.
    fn received(&mut self, id: u32) {
        let Some(incoming) = self.incoming.get_mut(&id) else { return };
        incoming.is_delivering = true;
        // The files are in place (modification times set); where each item is stays in `item_paths`.
        let top_level = incoming.receiver.finish();
        let action = Action::Received {
            transfer_id: id,
            tag: incoming.tag.clone(),
            offer: incoming.receiver.offer().clone(),
            root: incoming.receiver.root().to_path_buf(),
            paths: incoming.receiver.item_paths().to_vec(),
            top_level,
        };
        self.actions.push(action);
    }

    /// The owner is done with the files of a `Received` transfer: the peer is told how it ended (`Received`, `Dropped`,
    /// `Saved`, or `Failed`), and the transfer stops counting.
    pub fn finish_receiving(&mut self, transfer_id: u32, outcome: FileTransferOutcome, now: f64) {
        let Some(incoming) = self.incoming.get(&transfer_id) else { return };
        if !incoming.is_delivering {
            return;
        }
        let Some(mut done) = self.incoming.remove(&transfer_id) else { return };
        self.last_report.remove(&transfer_id);
        self.actions.push(Action::Send(ControlMessage::FileTransferEnded { transfer_id, outcome: outcome.clone() }));
        match &outcome {
            FileTransferOutcome::Failed { reason } => done.update.phase = Phase::Failed(reason.clone()),
            outcome => {
                done.update.done_bytes = done.update.total_bytes;
                done.update.phase = Phase::Finished(outcome.clone());
            }
        }
        self.report(done.tag.clone(), done.update, now, true);
        self.actions.push(Action::Ended { transfer_id, tag: done.tag, direction: Direction::Receiving, outcome: Ok(outcome) });
    }

    // MARK: Messages and cancelling

    /// Takes a control message about transfers (`offerFiles`, `fileOfferAnswer`, `fileAck`, `fileTransferEnded`,
    /// `cancelFileTransfer`). The owner calls `pump` after it, to send what an answer or an acknowledgement allows.
    pub fn handle(&mut self, message: &ControlMessage, now: f64) -> Handled {
        match message {
            ControlMessage::OfferFiles { value } => return Handled::Offer(value.clone()),
            ControlMessage::FileOfferAnswer { transfer_id, is_accepted, reason } => {
                self.answered(*transfer_id, *is_accepted, reason.clone(), now);
            }
            ControlMessage::FileAck { transfer_id, received_bytes } => self.acknowledged(*transfer_id, *received_bytes, now),
            ControlMessage::FileTransferEnded { transfer_id, outcome } => self.ended(*transfer_id, outcome.clone(), now),
            ControlMessage::CancelFileTransfer { transfer_id } => self.cancelled_by_peer(*transfer_id, now),
            _ => return Handled::NotMine,
        }
        Handled::Done
    }

    /// The peer cancelled it (or could not read a file): nothing more is sent, and what was received goes. The peer knows, so
    /// it is not told. A transfer whose data is all in is the owner's to finish.
    fn cancelled_by_peer(&mut self, id: u32, now: f64) {
        if self.outgoing.contains_key(&id) {
            self.finish_outgoing(id, Phase::Finished(FileTransferOutcome::Cancelled {}), Ok(FileTransferOutcome::Cancelled {}), now);
        } else {
            self.drop_incoming(id, "The transfer was cancelled.", false);
        }
    }

    /// The user cancels a transfer, of either direction. Returns true when one matched `id`. The peer is told unless it
    /// does not know the transfer (still in the queue).
    pub fn cancel(&mut self, transfer_id: u32, now: f64) -> bool {
        if let Some(transfer) = self.outgoing.get(&transfer_id) {
            if transfer.is_offered {
                self.actions.push(Action::Send(ControlMessage::CancelFileTransfer { transfer_id }));
            }
            self.finish_outgoing(transfer_id, Phase::Finished(FileTransferOutcome::Cancelled {}), Ok(FileTransferOutcome::Cancelled {}), now);
            return true;
        }
        self.incoming.get(&transfer_id).is_some_and(|incoming| !incoming.is_delivering) && self.drop_incoming(transfer_id, "Cancelled", true)
    }

    /// The connection went away: nothing can continue. The queue is emptied first, so that cancelling the one in flight does
    /// not offer the next.
    pub fn cancel_all(&mut self, now: f64) {
        self.queue.clear();
        for id in self.outgoing.keys().copied().collect::<Vec<_>>() {
            self.finish_outgoing(id, Phase::Finished(FileTransferOutcome::Cancelled {}), Ok(FileTransferOutcome::Cancelled {}), now);
        }
        for id in self.incoming.keys().copied().collect::<Vec<_>>() {
            self.drop_incoming(id, "The connection ended.", false);
        }
    }

    /// Ends an incoming transfer whose data is not all in: what was written goes, and whoever waits is told.
    fn drop_incoming(&mut self, id: u32, reason: &str, notify_peer: bool) -> bool {
        if self.incoming.get(&id).is_none_or(|incoming| incoming.is_delivering) {
            return false;
        }
        let Some(mut incoming) = self.incoming.remove(&id) else { return false };
        self.last_report.remove(&id);
        incoming.receiver.abort();
        if notify_peer {
            self.actions.push(Action::Send(ControlMessage::CancelFileTransfer { transfer_id: id }));
        }
        incoming.update.phase = Phase::Finished(FileTransferOutcome::Cancelled {});
        self.actions.push(Action::Update { tag: incoming.tag.clone(), update: incoming.update });
        self.actions.push(Action::Ended { transfer_id: id, tag: incoming.tag, direction: Direction::Receiving, outcome: Err(reason.into()) });
        true
    }

    fn report(&mut self, tag: T, update: FileTransferUpdate, now: f64, force: bool) {
        let id = update.transfer_id;
        if !force && self.last_report.get(&id).is_some_and(|last| now - last < UPDATE_INTERVAL) {
            return;
        }
        if update.is_final() {
            self.last_report.remove(&id);
        } else {
            self.last_report.insert(id, now);
        }
        self.actions.push(Action::Update { tag, update });
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use dm_protocol::NormalizedPoint;
    use dm_protocol::files::{CLIENT_IDS, SERVER_IDS};

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let path = std::env::temp_dir().join(format!("dm-endpoint-{name}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn file(&self, name: &str, size: usize) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, vec![7u8; size]).unwrap();
            path
        }

        fn folder(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn purpose() -> FilePurpose {
        FilePurpose::Drop { stream_id: 3, position: NormalizedPoint { x: 0.5, y: 0.5 } }
    }

    fn client() -> FileTransferEndpoint<&'static str> {
        FileTransferEndpoint::new(Configuration::new(CLIENT_IDS))
    }

    fn server() -> FileTransferEndpoint<&'static str> {
        let mut configuration = Configuration::new(SERVER_IDS);
        configuration.max_outgoing = usize::MAX;
        configuration.packets_per_pump = None;
        FileTransferEndpoint::new(configuration)
    }

    fn offered_ids(actions: &[Action<&'static str>]) -> Vec<u32> {
        actions
            .iter()
            .filter_map(|action| match action {
                Action::Send(ControlMessage::OfferFiles { value }) => Some(value.transfer_id),
                _ => None,
            })
            .collect()
    }

    fn phases(actions: &[Action<&'static str>]) -> Vec<Phase> {
        actions.iter().filter_map(|action| if let Action::Update { update, .. } = action { Some(update.phase.clone()) } else { None }).collect()
    }

    fn sent(actions: &[Action<&'static str>]) -> Vec<ControlMessage> {
        actions.iter().filter_map(|action| if let Action::Send(message) = action { Some(message.clone()) } else { None }).collect()
    }

    /// Applies what one end's owner has to carry out: its messages and chunks go to the other end (an offer is accepted into
    /// `stage/<id>`), and what it received is finished as `Received`.
    fn carry_out(
        actions: &[Action<&'static str>],
        own: &mut FileTransferEndpoint<&'static str>,
        other: &mut FileTransferEndpoint<&'static str>,
        stage: &Path,
        now: f64,
    ) {
        for action in actions {
            match action {
                Action::Send(message) => {
                    if let Handled::Offer(offer) = other.handle(message, now) {
                        let root = stage.join(offer.transfer_id.to_string());
                        other.accept(offer, "in", &root, now);
                    }
                }
                Action::Packet(packet) => other.receive(packet, now),
                Action::Received { transfer_id, .. } => own.finish_receiving(*transfer_id, FileTransferOutcome::Received {}, now),
                _ => {}
            }
        }
    }

    /// The two ends talk until neither has more to say. Returns what each owner was told, `(a, b)`.
    fn exchange(
        a: &mut FileTransferEndpoint<&'static str>,
        b: &mut FileTransferEndpoint<&'static str>,
        stage: &Path,
    ) -> (Vec<Action<&'static str>>, Vec<Action<&'static str>>) {
        let (mut told_a, mut told_b) = (Vec::new(), Vec::new());
        let mut now = 0.0;
        for _ in 0..10_000 {
            now += 0.2;
            a.pump(now);
            b.pump(now);
            let (from_a, from_b) = (a.take_actions(), b.take_actions());
            if from_a.is_empty() && from_b.is_empty() {
                break;
            }
            carry_out(&from_a, a, b, stage, now);
            carry_out(&from_b, b, a, stage, now);
            told_a.extend(from_a);
            told_b.extend(from_b);
        }
        (told_a, told_b)
    }

    #[test]
    fn the_first_transfer_is_offered_at_once_and_the_next_waits() {
        let scratch = Scratch::new("queue");
        let mut endpoint = client();
        assert_eq!(endpoint.offer(&[scratch.file("a.txt", 10)], purpose(), "a", 0.0), Some(1));
        assert_eq!(endpoint.offer(&[scratch.file("b.txt", 10)], purpose(), "b", 0.0), Some(2));
        let actions = endpoint.take_actions();
        assert_eq!(offered_ids(&actions), [1]);
        assert_eq!(phases(&actions), [Phase::Queued, Phase::Waiting, Phase::Queued]);
        // The second is offered when the first has ended.
        endpoint.handle(&ControlMessage::FileOfferAnswer { transfer_id: 1, is_accepted: true, reason: None }, 0.1);
        endpoint.handle(&ControlMessage::FileTransferEnded { transfer_id: 1, outcome: FileTransferOutcome::Dropped {} }, 0.2);
        let actions = endpoint.take_actions();
        assert_eq!(offered_ids(&actions), [2]);
        assert!(phases(&actions).contains(&Phase::Finished(FileTransferOutcome::Dropped {})));
    }

    #[test]
    fn an_answer_is_taken_only_for_an_offer_the_peer_was_sent_and_only_once() {
        let scratch = Scratch::new("answers");
        let mut endpoint = client();
        endpoint.offer(&[scratch.file("a.txt", 10)], purpose(), "a", 0.0);
        endpoint.offer(&[scratch.file("b.txt", 10)], purpose(), "b", 0.0);
        endpoint.take_actions();
        // The second is still queued here: an answer for it is not one.
        endpoint.handle(&ControlMessage::FileOfferAnswer { transfer_id: 2, is_accepted: true, reason: None }, 0.1);
        assert!(!endpoint.pump(0.1));
        assert!(endpoint.take_actions().is_empty());
        // A transfer of nothing has no sender: its second answer changes nothing either.
        let mut empty = client();
        let folder = scratch.folder("nothing");
        fs::create_dir_all(&folder).unwrap();
        empty.offer(&[folder], purpose(), "e", 0.0);
        empty.take_actions();
        empty.handle(&ControlMessage::FileOfferAnswer { transfer_id: 1, is_accepted: true, reason: None }, 0.1);
        assert_eq!(phases(&empty.take_actions()), [Phase::Transferring]);
        empty.handle(&ControlMessage::FileOfferAnswer { transfer_id: 1, is_accepted: false, reason: None }, 0.2);
        assert!(empty.take_actions().is_empty());
    }

    #[test]
    fn a_server_offers_every_transfer_at_once() {
        let scratch = Scratch::new("many");
        let mut endpoint = server();
        let first = endpoint.offer(&[scratch.file("a.txt", 10)], purpose(), "a", 0.0).unwrap();
        let second = endpoint.offer(&[scratch.file("b.txt", 10)], purpose(), "b", 0.0).unwrap();
        assert!(SERVER_IDS.contains(&first) && second == first + 1);
        assert_eq!(offered_ids(&endpoint.take_actions()), [first, second]);
    }

    #[test]
    fn an_accepted_transfer_sends_chunks_as_far_as_the_window_allows() {
        let scratch = Scratch::new("window");
        let mut endpoint = client();
        endpoint.offer(&[scratch.file("big.bin", 1 << 20)], purpose(), "big", 0.0);
        endpoint.handle(&ControlMessage::FileOfferAnswer { transfer_id: 1, is_accepted: true, reason: None }, 0.0);
        endpoint.take_actions();
        let has_more = endpoint.pump(0.0);
        let sent: usize = endpoint.take_actions().iter().map(|action| if let Action::Packet(packet) = action { packet.data.len() } else { 0 }).sum();
        // The first window is 128 KiB and a chunk 16 KiB.
        assert_eq!(sent, 128 << 10);
        assert!(!has_more);
        // Nothing more until the peer acknowledges.
        assert!(!endpoint.pump(0.01));
        assert!(endpoint.take_actions().is_empty());
        endpoint.handle(&ControlMessage::FileAck { transfer_id: 1, received_bytes: 64 << 10 }, 0.02);
        endpoint.pump(0.02);
        assert!(endpoint.take_actions().iter().any(|action| matches!(action, Action::Packet(_))));
    }

    #[test]
    fn the_chunks_of_one_pump_are_limited_and_the_rest_waits_for_the_next() {
        let scratch = Scratch::new("budget");
        let mut configuration = Configuration::new(CLIENT_IDS);
        configuration.packets_per_pump = Some(3);
        let mut endpoint: FileTransferEndpoint<&str> = FileTransferEndpoint::new(configuration);
        endpoint.offer(&[scratch.file("big.bin", 1 << 20)], purpose(), "big", 0.0);
        endpoint.handle(&ControlMessage::FileOfferAnswer { transfer_id: 1, is_accepted: true, reason: None }, 0.0);
        endpoint.take_actions();
        assert!(endpoint.pump(0.0));
        assert_eq!(endpoint.take_actions().len(), 3);
        assert!(endpoint.pump(0.0));
        assert_eq!(endpoint.take_actions().len(), 3);
    }

    #[test]
    fn a_refusal_ends_the_transfer_and_offers_the_next() {
        let scratch = Scratch::new("refused");
        let mut endpoint = client();
        endpoint.offer(&[scratch.file("a.txt", 10)], purpose(), "a", 0.0);
        endpoint.offer(&[scratch.file("b.txt", 10)], purpose(), "b", 0.0);
        endpoint.take_actions();
        endpoint.handle(&ControlMessage::FileOfferAnswer { transfer_id: 1, is_accepted: false, reason: Some("Not enough space".into()) }, 0.1);
        let actions = endpoint.take_actions();
        assert!(phases(&actions).contains(&Phase::Failed("Not enough space".into())));
        assert_eq!(offered_ids(&actions), [2]);
        assert!(actions.iter().any(|action| matches!(action, Action::Ended { transfer_id: 1, tag: "a", outcome: Err(reason), .. } if reason == "Not enough space")));
    }

    #[test]
    fn cancelling_tells_the_peer_only_of_an_offered_transfer() {
        let scratch = Scratch::new("cancel");
        let mut endpoint = client();
        endpoint.offer(&[scratch.file("a.txt", 10)], purpose(), "a", 0.0);
        endpoint.offer(&[scratch.file("b.txt", 10)], purpose(), "b", 0.0);
        endpoint.take_actions();
        // The queued one: nobody to tell.
        assert!(endpoint.cancel(2, 0.1));
        let actions = endpoint.take_actions();
        assert!(sent(&actions).is_empty());
        assert_eq!(phases(&actions), [Phase::Finished(FileTransferOutcome::Cancelled {})]);
        // The offered one: the peer is told.
        assert!(endpoint.cancel(1, 0.2));
        assert!(sent(&endpoint.take_actions()).contains(&ControlMessage::CancelFileTransfer { transfer_id: 1 }));
        assert!(endpoint.is_empty());
        assert!(!endpoint.cancel(1, 0.3));
    }

    #[test]
    fn losing_the_connection_cancels_everything_without_offering_the_next() {
        let scratch = Scratch::new("lost");
        let mut endpoint = client();
        endpoint.offer(&[scratch.file("a.txt", 10)], purpose(), "a", 0.0);
        endpoint.offer(&[scratch.file("b.txt", 10)], purpose(), "b", 0.0);
        endpoint.take_actions();
        endpoint.cancel_all(1.0);
        let actions = endpoint.take_actions();
        assert!(offered_ids(&actions).is_empty());
        assert_eq!(phases(&actions).len(), 2);
        assert_eq!(actions.iter().filter(|action| matches!(action, Action::Ended { .. })).count(), 2);
        assert!(endpoint.is_empty());
    }

    #[test]
    fn progress_is_reported_ten_times_a_second_at_most() {
        let scratch = Scratch::new("progress");
        let mut endpoint = client();
        endpoint.offer(&[scratch.file("big.bin", 1 << 20)], purpose(), "big", 0.0);
        endpoint.handle(&ControlMessage::FileOfferAnswer { transfer_id: 1, is_accepted: true, reason: None }, 0.0);
        endpoint.pump(0.0);
        endpoint.take_actions();
        endpoint.handle(&ControlMessage::FileAck { transfer_id: 1, received_bytes: 16 << 10 }, 0.01);
        assert!(phases(&endpoint.take_actions()).is_empty());
        endpoint.handle(&ControlMessage::FileAck { transfer_id: 1, received_bytes: 32 << 10 }, 0.2);
        let done: Vec<u64> = endpoint
            .take_actions()
            .into_iter()
            .filter_map(|action| if let Action::Update { update, .. } = action { Some(update.done_bytes) } else { None })
            .collect();
        assert_eq!(done, [32 << 10]);
    }

    #[test]
    fn nothing_to_send_is_a_failure_that_never_became_a_transfer() {
        let mut endpoint = client();
        assert_eq!(endpoint.offer(&[PathBuf::from("does-not-exist.txt")], purpose(), "x", 0.0), None);
        let actions = endpoint.take_actions();
        assert!(matches!(&actions[..], [Action::Update { update, .. }] if update.transfer_id == 0 && matches!(update.phase, Phase::Failed(_))));
        assert!(endpoint.is_empty());
    }

    #[test]
    fn phase_sort_rank_matches_mac_active_queued_final_order() {
        assert!(Phase::Waiting.sort_rank() < Phase::Queued.sort_rank());
        assert!(Phase::Transferring.sort_rank() < Phase::Queued.sort_rank());
        assert_eq!(Phase::Waiting.sort_rank(), Phase::Transferring.sort_rank());
        assert!(Phase::Queued.sort_rank() < Phase::Finished(FileTransferOutcome::Dropped {}).sort_rank());
        assert!(Phase::Queued.sort_rank() < Phase::Failed("err".into()).sort_rank());
    }

    #[test]
    fn files_and_folders_go_from_a_client_to_a_server_and_both_owners_are_told() {
        let scratch = Scratch::new("upload");
        let stage = scratch.folder("stage");
        let (mut client, mut server) = (client(), server());
        let folder = scratch.folder("tree");
        fs::create_dir_all(folder.join("inner")).unwrap();
        fs::write(folder.join("inner/c.bin"), vec![3u8; 100_000]).unwrap();
        client.offer(&[scratch.file("up.bin", 300_000), folder], purpose(), "up", 0.0);
        let (told_client, told_server) = exchange(&mut client, &mut server, &stage);
        assert_eq!(told_server.iter().filter(|action| matches!(action, Action::Received { transfer_id: 1, tag: "in", .. })).count(), 1);
        // Every item by index (a drag out looks them up so), but only the two top-level ones to move or drop: moving the
        // folder and then its own items again failed (review 1e3d855..2b84075, P1).
        let root = stage.join("1");
        let received = told_server.iter().find_map(|action| match action {
            Action::Received { paths, top_level, .. } => Some((paths.clone(), top_level.clone())),
            _ => None,
        });
        let (paths, top_level) = received.unwrap();
        assert_eq!(paths, [root.join("up.bin"), root.join("tree"), root.join("tree/inner"), root.join("tree/inner/c.bin")]);
        assert_eq!(top_level, [root.join("up.bin"), root.join("tree")]);
        assert!(told_client.iter().any(|action| matches!(action, Action::Ended { direction: Direction::Sending, outcome: Ok(FileTransferOutcome::Received {}), .. })));
        assert!(told_client.iter().any(|action| matches!(action, Action::Update { update, .. } if update.phase == Phase::Finished(FileTransferOutcome::Received {}))));
        assert!(client.is_empty() && server.is_empty());
        assert_eq!(fs::read(stage.join("1").join("up.bin")).unwrap().len(), 300_000);
        assert_eq!(fs::read(stage.join("1").join("tree/inner/c.bin")).unwrap().len(), 100_000);
    }

    #[test]
    fn a_server_sends_to_a_client_and_the_ends_work_both_ways_at_once() {
        let scratch = Scratch::new("both");
        let stage = scratch.folder("stage");
        let (mut client, mut server) = (client(), server());
        client.offer(&[scratch.file("up.bin", 200_000)], purpose(), "up", 0.0);
        let drag = server.offer(&[scratch.file("down.bin", 250_000)], FilePurpose::DragOut { drag_id: 5 }, "down", 0.0).unwrap();
        let (told_client, told_server) = exchange(&mut client, &mut server, &stage);
        assert!(told_client.iter().any(|action| matches!(action, Action::Received { transfer_id, .. } if *transfer_id == drag)));
        assert!(told_server.iter().any(|action| matches!(action, Action::Received { transfer_id: 1, .. })));
        assert!(told_server.iter().any(|action| matches!(action, Action::Ended { transfer_id, direction: Direction::Sending, outcome: Ok(FileTransferOutcome::Received {}), .. } if *transfer_id == drag)));
        assert!(client.is_empty() && server.is_empty());
        assert_eq!(fs::read(stage.join(drag.to_string()).join("down.bin")).unwrap().len(), 250_000);
    }

    #[test]
    fn a_receiver_that_refuses_ends_the_senders_transfer_with_the_reason() {
        let scratch = Scratch::new("refuse-all");
        let (mut client, mut server) = (client(), server());
        client.offer(&[scratch.file("a.txt", 10)], purpose(), "a", 0.0);
        let offer = {
            let Some(Action::Send(message)) = client.take_actions().into_iter().find(|action| matches!(action, Action::Send(_))) else { panic!("an offer") };
            let Handled::Offer(offer) = server.handle(&message, 0.0) else { panic!("an offer") };
            offer
        };
        server.refuse(&offer, "in", "No thanks".into());
        for action in server.take_actions() {
            if let Action::Send(message) = action {
                client.handle(&message, 0.1);
            }
        }
        let actions = client.take_actions();
        assert!(actions.iter().any(|action| matches!(action, Action::Ended { outcome: Err(reason), .. } if reason == "No thanks")));
        assert!(client.is_empty());
    }

    #[test]
    fn an_offer_with_an_id_of_this_sides_own_range_is_refused() {
        let scratch = Scratch::new("own-range");
        let mut endpoint = client();
        let offer = FileOffer { transfer_id: *CLIENT_IDS.start(), items: Vec::new(), total_bytes: 0, purpose: purpose() };
        endpoint.accept(offer, "in", &scratch.folder("own"), 0.0);
        let actions = endpoint.take_actions();
        assert!(matches!(&sent(&actions)[..], [ControlMessage::FileOfferAnswer { is_accepted: false, reason: Some(reason), .. }] if reason == "Invalid transfer"));
        assert!(endpoint.is_empty());
    }

    #[test]
    fn a_volume_without_room_refuses_and_leaves_no_folder() {
        let scratch = Scratch::new("space");
        let mut configuration = Configuration::new(CLIENT_IDS);
        configuration.free_bytes = |_| Some(1 << 20);
        let mut endpoint: FileTransferEndpoint<&str> = FileTransferEndpoint::new(configuration);
        let offer = FileOffer {
            transfer_id: 0x8000_0001,
            items: vec![dm_protocol::FileItem {
                relative_path: "big.bin".into(),
                kind: dm_protocol::FileItemKind::File {},
                size: 10 << 20,
                modified_at: None,
                is_executable: false,
            }],
            total_bytes: 10 << 20,
            purpose: purpose(),
        };
        let root = scratch.folder("room");
        endpoint.accept(offer, "in", &root, 0.0);
        let actions = endpoint.take_actions();
        assert!(sent(&actions).iter().any(|message| matches!(message, ControlMessage::FileOfferAnswer { is_accepted: false, reason: Some(reason), .. } if reason == "Not enough space")));
        assert!(!root.exists());
        assert!(endpoint.is_empty());
    }

    #[test]
    fn a_received_transfer_counts_until_the_owner_finishes_it() {
        let scratch = Scratch::new("count");
        let mut configuration = Configuration::new(SERVER_IDS);
        configuration.max_incoming = 1;
        let mut endpoint: FileTransferEndpoint<&str> = FileTransferEndpoint::new(configuration);
        let mut peer = client();
        peer.offer(&[scratch.file("a.txt", 10), scratch.file("b.txt", 10)], purpose(), "a", 0.0);
        peer.offer(&[scratch.file("c.txt", 10)], purpose(), "c", 0.0);
        let first = peer.take_actions();
        let Some(Action::Send(message)) = first.iter().find(|action| matches!(action, Action::Send(ControlMessage::OfferFiles { .. }))) else {
            panic!("an offer");
        };
        let Handled::Offer(offer) = endpoint.handle(message, 0.0) else { panic!("an offer") };
        endpoint.accept(offer, "a", &scratch.folder("one"), 0.0);
        endpoint.take_actions();
        peer.handle(&ControlMessage::FileOfferAnswer { transfer_id: 1, is_accepted: true, reason: None }, 0.0);
        peer.pump(0.0);
        for action in peer.take_actions() {
            if let Action::Packet(packet) = action {
                endpoint.receive(&packet, 0.0);
            }
        }
        let actions = endpoint.take_actions();
        assert!(actions.iter().any(|action| matches!(action, Action::Received { transfer_id: 1, tag: "a", .. })));
        // Delivered or not, a second transfer is one too many until the first is finished.
        let second = FileOffer { transfer_id: 1_000_002, items: Vec::new(), total_bytes: 0, purpose: purpose() };
        endpoint.accept(second.clone(), "b", &scratch.folder("two"), 1.0);
        assert!(matches!(&sent(&endpoint.take_actions())[..], [ControlMessage::FileOfferAnswer { is_accepted: false, reason: Some(reason), .. }] if reason == "Too many transfers"));
        endpoint.finish_receiving(1, FileTransferOutcome::Dropped {}, 2.0);
        let actions = endpoint.take_actions();
        assert!(sent(&actions).contains(&ControlMessage::FileTransferEnded { transfer_id: 1, outcome: FileTransferOutcome::Dropped {} }));
        assert!(actions.iter().any(|action| matches!(action, Action::Ended { transfer_id: 1, outcome: Ok(FileTransferOutcome::Dropped {}), .. })));
        endpoint.accept(second, "b", &scratch.folder("two"), 3.0);
        assert!(matches!(&sent(&endpoint.take_actions())[..], [ControlMessage::FileOfferAnswer { is_accepted: true, .. }]));
    }

    #[test]
    fn a_transfer_with_nothing_to_send_is_complete_at_once() {
        let scratch = Scratch::new("empty");
        let mut endpoint = server();
        let offer = FileOffer {
            transfer_id: 1,
            items: vec![dm_protocol::FileItem {
                relative_path: "empty".into(),
                kind: dm_protocol::FileItemKind::Directory {},
                size: 0,
                modified_at: None,
                is_executable: false,
            }],
            total_bytes: 0,
            purpose: purpose(),
        };
        endpoint.accept(offer, "in", &scratch.folder("e"), 0.0);
        let actions = endpoint.take_actions();
        assert!(matches!(&actions[0], Action::Send(ControlMessage::FileOfferAnswer { is_accepted: true, .. })));
        assert!(matches!(&actions[1], Action::Received { transfer_id: 1, paths, .. } if paths.len() == 1));
        assert!(scratch.folder("e").join("empty").is_dir());
    }

    #[test]
    fn the_peer_cancelling_an_incoming_transfer_removes_what_was_written_and_releases_the_owner() {
        let scratch = Scratch::new("peer-cancel");
        let mut endpoint = server();
        let mut peer = client();
        peer.offer(&[scratch.file("big.bin", 1 << 20)], purpose(), "big", 0.0);
        let Some(Action::Send(message)) = peer.take_actions().into_iter().find(|action| matches!(action, Action::Send(_))) else { panic!("an offer") };
        let Handled::Offer(offer) = endpoint.handle(&message, 0.0) else { panic!("an offer") };
        let root = scratch.folder("stage");
        endpoint.accept(offer, "in", &root, 0.0);
        endpoint.take_actions();
        peer.handle(&ControlMessage::FileOfferAnswer { transfer_id: 1, is_accepted: true, reason: None }, 0.0);
        peer.pump(0.0);
        for action in peer.take_actions() {
            if let Action::Packet(packet) = action {
                endpoint.receive(&packet, 0.0);
            }
        }
        endpoint.take_actions();
        assert_eq!(endpoint.handle(&ControlMessage::CancelFileTransfer { transfer_id: 1 }, 1.0), Handled::Done);
        let actions = endpoint.take_actions();
        assert!(sent(&actions).is_empty());
        assert!(actions.iter().any(|action| matches!(action, Action::Ended { transfer_id: 1, direction: Direction::Receiving, outcome: Err(_), .. })));
        assert!(endpoint.is_empty());
        assert!(!root.join("big.bin").exists());
    }

    #[test]
    fn the_user_cancelling_an_incoming_transfer_tells_the_peer() {
        let scratch = Scratch::new("user-cancel");
        let mut endpoint = client();
        let offer = FileOffer {
            transfer_id: 0x8000_0001,
            items: vec![dm_protocol::FileItem {
                relative_path: "x.bin".into(),
                kind: dm_protocol::FileItemKind::File {},
                size: 1000,
                modified_at: None,
                is_executable: false,
            }],
            total_bytes: 1000,
            purpose: FilePurpose::DragOut { drag_id: 1 },
        };
        endpoint.accept(offer, "drag", &scratch.folder("stage"), 0.0);
        endpoint.take_actions();
        assert!(endpoint.cancel(0x8000_0001, 0.5));
        let actions = endpoint.take_actions();
        assert_eq!(sent(&actions), [ControlMessage::CancelFileTransfer { transfer_id: 0x8000_0001 }]);
        assert!(endpoint.is_empty());
    }

    #[test]
    fn the_owner_can_refuse_an_offer_it_does_not_want_and_everything_is_reported() {
        let mut endpoint = client();
        let offer = FileOffer { transfer_id: 0x8000_0001, items: Vec::new(), total_bytes: 0, purpose: purpose() };
        endpoint.refuse(&offer, "pic", "Unexpected picture".into());
        let actions = endpoint.take_actions();
        assert_eq!(sent(&actions).len(), 1);
        assert!(matches!(&actions[2], Action::Ended { transfer_id: 0x8000_0001, tag: "pic", outcome: Err(reason), .. } if reason == "Unexpected picture"));
        assert!(endpoint.is_empty());
    }

    #[test]
    fn other_messages_are_not_transfer_messages() {
        let mut endpoint = client();
        assert_eq!(endpoint.handle(&ControlMessage::Ping { client_time: 0 }, 0.0), Handled::NotMine);
    }
}
