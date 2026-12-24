//! File transfers of one connection (protocol 16; `FileTransferEndpoint` in `DMFileTransfer` is the Mac's side, and
//! `dm_core::file_transfer_endpoint` the same state machine in Rust, which this and the clients share). A thread of its
//! own owns the endpoint, so that writing files and the wait for acknowledgements never hold up the session's reader: it
//! gets the transfer messages and the `file` frames from there.
//!
//! The client's uploads are written to a folder of their own under `Incoming`. Those meant for a drop point are dropped
//! there by the input thread (`win::drop_source`) and stay in their folder for the app to copy (removed after a day);
//! the others, and drops no app took, are moved to the save folder. Files the
//! server offers (dragging out of a window) wait for the client's answer and acknowledgements, which pace them.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::sync::mpsc::{self, Receiver as Inbox, Sender as Jobs};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// Speed of a transfer is logged this often while it runs.
const REPORT_EVERY: Duration = Duration::from_secs(5);

use dm_core::file_transfer_endpoint::{Action, Configuration, FileTransferEndpoint, Handled, Reason};
use dm_core::transfer::move_into;
use dm_protocol::files::{CLIENT_IDS, SERVER_IDS};
use dm_protocol::{ControlMessage, FileOffer, FilePacket, FilePurpose, FileTransferOutcome, WireMessage};

use super::Server;
use super::input::{DropResult, Dropper};
use super::outbox::Outbox;
use super::stream::StreamTable;
use crate::localization::text;
use crate::log;
use crate::win::drop_source::{DropFinish, PendingDrop};
use crate::win::known_folder;

/// How long a delivery thread waits on an in-flight target `IDropTarget::Drop` (e.g. a confirmation dialog).
const PENDING_DROP_WAIT: Duration = Duration::from_secs(600);
/// Folders left behind by a crash are removed after this long.
const STALE_AFTER: Duration = Duration::from_secs(24 * 3600);

enum Job {
    Message(ControlMessage),
    Packet(FilePacket),
    Offer { paths: Vec<PathBuf>, purpose: FilePurpose },
    /// A PNG taken for `requestScreenshot`.
    Screenshot { png: Vec<u8>, request_id: u32 },
    /// The files of an upload were put where they belong (or not): the client is told.
    Delivered { transfer_id: u32, outcome: FileTransferOutcome },
    Stop,
}

/// What a transfer is for (the endpoint's owner tag).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tag {
    /// Files the client sends (a drop, or files to save).
    Upload,
    /// The files of a drag pulled out of a window.
    DragOut,
    /// A window picture: its folder goes when the transfer ends, and the client is told if it cannot be offered.
    Screenshot { request_id: u32, folder: PathBuf },
}

/// The words of a refusal, in the server's language.
fn reason_text(reason: &Reason) -> String {
    match reason {
        Reason::InvalidTransfer | Reason::InvalidFiles(_) => text("transfer.invalid", &[]),
        Reason::TooManyTransfers => text("transfer.busy", &[]),
        Reason::NoSpace => text("transfer.no_space", &[]),
        Reason::CannotStage => text("transfer.failed", &[("error", "Incoming".into())]),
        Reason::TransferFailed(failure) => text("transfer.failed", &[("error", failure.to_string())]),
    }
}

/// Handle on the transfers of a connection; dropping it ends them.
pub struct Transfers {
    jobs: Jobs<Job>,
}

/// What a drop needs: the streams, to find the window, and the input thread, to move the pointer.
#[derive(Clone)]
pub struct Drops {
    pub streams: Weak<StreamTable>,
    pub dropper: Dropper,
}

impl Transfers {
    pub fn start(server: Arc<Server>, outbox: Outbox, drops: Drops) -> Self {
        let (jobs, inbox) = mpsc::channel();
        let own_jobs = jobs.clone();
        let _ = thread::Builder::new().name("file transfers".into()).spawn(move || State::new(server, outbox, drops, own_jobs).run(inbox));
        Self { jobs }
    }

    /// Takes a control message about transfers. Returns false for any other message.
    pub fn handle(&self, message: &ControlMessage) -> bool {
        let is_transfer_message = matches!(
            message,
            ControlMessage::OfferFiles { .. }
                | ControlMessage::FileOfferAnswer { .. }
                | ControlMessage::FileAck { .. }
                | ControlMessage::FileTransferEnded { .. }
                | ControlMessage::CancelFileTransfer { .. }
        );
        if is_transfer_message {
            let _ = self.jobs.send(Job::Message(message.clone()));
        }
        is_transfer_message
    }

    pub fn receive(&self, packet: FilePacket) {
        let _ = self.jobs.send(Job::Packet(packet));
    }

    /// A handle for offering files to the client from other threads (the files of a drag pulled out of a window).
    pub fn offers(&self) -> Offers {
        Offers { jobs: self.jobs.clone() }
    }
}

/// Offers files to the client (`Transfers::offers`).
#[derive(Clone)]
pub struct Offers {
    jobs: Jobs<Job>,
}

impl Offers {
    pub fn offer(&self, paths: Vec<PathBuf>, purpose: FilePurpose) {
        let _ = self.jobs.send(Job::Offer { paths, purpose });
    }
}

impl Offers {
    /// Offers the PNG of a window picture; the file is removed when the transfer ends.
    pub fn offer_screenshot(&self, png: Vec<u8>, request_id: u32) {
        let _ = self.jobs.send(Job::Screenshot { png, request_id });
    }
}

impl Drop for Transfers {
    fn drop(&mut self) {
        let _ = self.jobs.send(Job::Stop);
    }
}

/// Where the time of a transfer goes, for the log: how long the files took to write (`busy`) against the whole.
struct Timing {
    started: Instant,
    last_report: Instant,
    bytes_at_last_report: u64,
    busy: Duration,
    /// The bytes received so far (a transfer that fails is summed up with them).
    received: u64,
}

impl Timing {
    fn new() -> Self {
        let now = Instant::now();
        Self { started: now, last_report: now, bytes_at_last_report: 0, busy: Duration::ZERO, received: 0 }
    }

    /// A line for the log if `REPORT_EVERY` has passed: speed since the last one, and the share of the time spent writing.
    fn report(&mut self, id: u32, received: u64, total: u64) {
        let now = Instant::now();
        let since = now.duration_since(self.last_report);
        if since < REPORT_EVERY {
            return;
        }
        let rate = (received - self.bytes_at_last_report) as f64 / since.as_secs_f64() / 1e6;
        let elapsed = now.duration_since(self.started).as_secs_f64();
        log!(
            "transfer {id}: {:.0} of {:.0} MB, {rate:.1} MB/s now, writing took {:.0}% of {elapsed:.0} s",
            received as f64 / 1e6,
            total as f64 / 1e6,
            self.busy.as_secs_f64() / elapsed * 100.0
        );
        self.last_report = now;
        self.bytes_at_last_report = received;
    }

    fn summary(&self, received: u64) -> String {
        let elapsed = self.started.elapsed().as_secs_f64().max(0.001);
        format!(
            "{:.1} MB in {elapsed:.1} s ({:.1} MB/s), writing took {:.1} s",
            received as f64 / 1e6,
            received as f64 / elapsed / 1e6,
            self.busy.as_secs_f64()
        )
    }
}

struct State {
    server: Arc<Server>,
    outbox: Outbox,
    drops: Drops,
    /// The thread's own queue, for the deliveries to report back on.
    jobs: Jobs<Job>,
    root: PathBuf,
    files: FileTransferEndpoint<Tag>,
    /// How long each upload takes, for the log.
    timings: HashMap<u32, Timing>,
    started: Instant,
}

impl State {
    fn new(server: Arc<Server>, outbox: Outbox, drops: Drops, jobs: Jobs<Job>) -> Self {
        let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let root = base.join("DeskMelt").join(server.arguments.folder_name()).join("Incoming");
        // Any number of offers may be out at once (a drag's files and a picture do not queue behind each other), and a
        // pump hands out everything the client's window allows: this thread has nothing else to do.
        let configuration = Configuration {
            max_outgoing: usize::MAX,
            packets_per_pump: None,
            free_bytes: dm_win::disk::free_bytes,
            reasons: reason_text,
            ..Configuration::new(SERVER_IDS)
        };
        Self { server, outbox, drops, jobs, root, files: FileTransferEndpoint::new(configuration), timings: HashMap::new(), started: Instant::now() }
    }

    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    fn run(mut self, inbox: Inbox<Job>) {
        remove_stale(&self.root);
        while let Ok(job) = inbox.recv() {
            match job {
                Job::Stop => break,
                Job::Message(message) => self.message(message),
                Job::Packet(packet) => self.packet(packet),
                Job::Offer { paths, purpose } => {
                    let now = self.now();
                    if self.files.offer(&paths, purpose, Tag::DragOut, now).is_none() {
                        log!("nothing to offer");
                    }
                }
                Job::Screenshot { png, request_id } => self.offer_screenshot(&png, request_id),
                Job::Delivered { transfer_id, outcome } => {
                    let now = self.now();
                    self.files.finish_receiving(transfer_id, outcome, now);
                }
            }
            self.carry_out();
        }
        // The connection is going: what is half received goes, and so do the pictures' folders.
        let now = self.now();
        self.files.cancel_all(now);
        self.carry_out();
    }

    fn message(&mut self, message: ControlMessage) {
        let now = self.now();
        if let Handled::Offer(offer) = self.files.handle(&message, now) {
            self.accept(offer, now);
        }
    }

    /// The client offers files: taken when uploads are allowed (the endpoint checks the rest and stages them).
    fn accept(&mut self, offer: FileOffer, now: f64) {
        if !self.server.settings.read().unwrap().allows_file_transfer {
            return self.files.refuse(&offer, Tag::Upload, text("transfer.off", &[]));
        }
        let id = offer.transfer_id;
        log!("offered transfer {id}: {} items, {} bytes", offer.items.len(), offer.total_bytes);
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |time| time.as_nanos());
        let directory = self.root.join(format!("{id}-{nanos}"));
        self.files.accept(offer, Tag::Upload, &directory, now);
    }

    fn packet(&mut self, packet: FilePacket) {
        let id = packet.transfer_id;
        let now = self.now();
        let written = Instant::now();
        self.files.receive(&packet, now);
        let busy = written.elapsed();
        // A chunk of a transfer that is gone (cancelled, failed) is not timed: nothing would remove its entry again.
        let Some((received, total)) = self.files.incoming_progress(id) else { return };
        let timing = self.timings.entry(id).or_insert_with(Timing::new);
        timing.busy += busy;
        timing.received = received;
        timing.report(id, received, total);
    }

    /// Does what the endpoint asked, until it asks for nothing more.
    fn carry_out(&mut self) {
        let now = self.now();
        self.files.pump(now);
        loop {
            let actions = self.files.take_actions();
            if actions.is_empty() {
                break;
            }
            for action in actions {
                self.carry_out_action(action);
            }
        }
    }

    fn carry_out_action(&mut self, action: Action<Tag>) {
        match action {
            Action::Send(message) => self.outbox.send(message),
            Action::Packet(packet) => self.outbox.send_wire(&WireMessage::File(packet)),
            // The client shows the progress; there is nothing on this side to update.
            Action::Update { .. } => {}
            // Only the top-level items are moved or dropped: a folder takes what is in it along.
            Action::Received { transfer_id, offer, root, top_level, .. } => {
                self.deliver_upload(transfer_id, offer.purpose, offer.total_bytes, root, top_level);
            }
            Action::Ended { transfer_id, tag, direction, outcome } => {
                let timing = self.timings.remove(&transfer_id);
                match (&outcome, direction) {
                    (Ok(outcome), _) => log!("transfer {transfer_id} ended: {outcome:?}"),
                    (Err(reason), _) => {
                        let summary = timing.map(|timing| format!(" ({})", timing.summary(timing.received))).unwrap_or_default();
                        log!("transfer {transfer_id} failed: {reason}{summary}");
                    }
                }
                if let Tag::Screenshot { request_id, folder } = tag {
                    let _ = fs::remove_dir_all(folder);
                    if let Err(reason) = outcome {
                        self.outbox.send(ControlMessage::ScreenshotFailed { request_id, reason });
                    }
                }
            }
        }
    }

    /// Everything of an upload has arrived: puts the files where they belong, and the client is told. A drop waits for the
    /// input thread and the app, and the next transfer must not wait for that, so this is a thread of its own.
    fn deliver_upload(&mut self, id: u32, purpose: FilePurpose, total_bytes: u64, directory: PathBuf, urls: Vec<PathBuf>) {
        let received = self.timings.remove(&id).map(|timing| timing.summary(total_bytes));
        let (server, drops, jobs) = (self.server.clone(), self.drops.clone(), self.jobs.clone());
        let delivery = move || {
            let started = Instant::now();
            let (outcome, remove_staging) = deliver(&server, &drops, &purpose, &urls);
            if remove_staging {
                let _ = fs::remove_dir_all(&directory);
            }
            log!(
                "transfer {id}: received {}; delivered in {:.1} s: {outcome:?}",
                received.unwrap_or_default(),
                started.elapsed().as_secs_f64()
            );
            let _ = jobs.send(Job::Delivered { transfer_id: id, outcome });
        };
        let _ = thread::Builder::new().name("file delivery".into()).spawn(delivery);
    }

    // MARK: Sending

    /// Writes the picture to a folder of its own and offers it. The client is told if that fails.
    fn offer_screenshot(&mut self, png: &[u8], request_id: u32) {
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |time| time.as_nanos());
        let directory = self.root.join(format!("screenshot-{request_id}-{nanos}"));
        let path = directory.join("Screenshot.png");
        let written = fs::create_dir_all(&directory).and_then(|()| fs::write(&path, png));
        if let Err(error) = written {
            let _ = fs::remove_dir_all(&directory);
            let reason = text("screenshot.failed", &[("error", error.to_string())]);
            return self.outbox.send(ControlMessage::ScreenshotFailed { request_id, reason });
        }
        let now = self.now();
        let tag = Tag::Screenshot { request_id, folder: directory.clone() };
        if self.files.offer(&[path], FilePurpose::Screenshot { request_id }, tag, now).is_none() {
            let _ = fs::remove_dir_all(&directory);
            let reason = text("screenshot.failed", &[("error", "offer".into())]);
            self.outbox.send(ControlMessage::ScreenshotFailed { request_id, reason });
        }
    }
}

/// Puts the files where the client wanted them: dropped at the point it chose when an app takes them there, else in
/// the save folder.
fn deliver(server: &Server, drops: &Drops, purpose: &FilePurpose, paths: &[PathBuf]) -> (FileTransferOutcome, bool) {
    if let FilePurpose::Drop { stream_id, position } = purpose
        && let Some(table) = drops.streams.upgrade()
        && let Some((target, focus)) =
            table.with(*stream_id, |stream| (!stream.is_ended()).then(|| (stream.source(), stream.focus()))).flatten()
    {
        // Copies made by the app carry the mark, as saved files do.
        for path in paths {
            known_folder::mark_downloaded(path);
        }
        let result = drops.dropper.drop_files(target, focus, *position, paths.to_vec());
        return finish_drop(
            result,
            |pending| pending.wait_timeout(PENDING_DROP_WAIT),
            || save(server, paths),
        );
    }
    save_outcome(save(server, paths))
}

fn save_outcome(outcome: FileTransferOutcome) -> (FileTransferOutcome, bool) {
    let remove_staging = matches!(outcome, FileTransferOutcome::Saved { .. });
    (outcome, remove_staging)
}

fn finish_drop(
    result: DropResult,
    wait_pending: impl FnOnce(PendingDrop) -> DropFinish,
    save_files: impl FnOnce() -> FileTransferOutcome,
) -> (FileTransferOutcome, bool) {
    let finish = match result {
        DropResult::Accepted => DropFinish::Accepted,
        DropResult::Rejected => DropFinish::Rejected,
        DropResult::Pending(pending) => wait_pending(pending),
        DropResult::Uncertain => DropFinish::Uncertain,
    };
    match finish {
        DropFinish::Accepted => (FileTransferOutcome::Dropped {}, false),
        DropFinish::Rejected => save_outcome(save_files()),
        DropFinish::Uncertain => {
            (FileTransferOutcome::Failed { reason: text("transfer.failed", &[("error", "drop timed out".into())]) }, false)
        }
    }
}

fn save(server: &Server, paths: &[PathBuf]) -> FileTransferOutcome {
    let configured = server.settings.read().unwrap().file_save_folder.trim().to_string();
    let folder = if configured.is_empty() { known_folder::downloads() } else { PathBuf::from(configured) };
    match move_into(paths, &folder) {
        Ok(moved) => {
            for path in &moved {
                known_folder::mark_downloaded(path);
            }
            let folder_name = folder.file_name().map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned());
            FileTransferOutcome::Saved { folder_name }
        }
        Err(error) => FileTransferOutcome::Failed { reason: text("transfer.failed", &[("error", error.to_string())]) },
    }
}

/// The client sends IDs from `CLIENT_IDS`; the endpoint refuses offers with others.
const _: () = assert!(*CLIENT_IDS.end() < *SERVER_IDS.start());

fn remove_stale(root: &std::path::Path) {
    let Ok(entries) = fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let is_stale = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > STALE_AFTER);
        if is_stale {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_drop_falls_back_to_save_and_cleans_staging() {
        let mut saved = false;
        let (outcome, remove) = finish_drop(
            DropResult::Rejected,
            |_| unreachable!(),
            || {
                saved = true;
                FileTransferOutcome::Saved { folder_name: "Downloads".into() }
            },
        );
        assert!(saved);
        assert_eq!(outcome, FileTransferOutcome::Saved { folder_name: "Downloads".into() });
        assert!(remove);
    }

    #[test]
    fn uncertain_drop_never_saves_to_downloads_or_deletes_staging() {
        let (outcome, remove) = finish_drop(
            DropResult::Uncertain,
            |_| unreachable!(),
            || panic!("must not move files to Downloads when drop status is uncertain"),
        );
        assert!(matches!(outcome, FileTransferOutcome::Failed { .. }));
        assert!(!remove);
    }

    #[test]
    fn failed_save_preserves_staging_folder() {
        let (outcome, remove) = finish_drop(
            DropResult::Rejected,
            |_| unreachable!(),
            || FileTransferOutcome::Failed { reason: "disk full".into() },
        );
        assert_eq!(outcome, FileTransferOutcome::Failed { reason: "disk full".into() });
        assert!(!remove);
    }
}
