//! The files of a drag out of a remote window on their way here. The local drag (the Windows client's `viewer::dragout`) is a data object of
//! virtual files; when the drop target wants the first file's contents, the drag asks the server to send them
//! (`requestDragOut`) and waits on an `Arrival`, which the receiving side (the client's `picture`, on the connection's driver
//! thread) completes when the transfer is in or failed.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use dm_core::transfer::{components, windows_component};
use dm_protocol::{FileItem, FileItemKind};

/// How long a drop waits for the files to arrive (the Mac client waits as long).
pub const ARRIVAL_TIMEOUT: Duration = Duration::from_secs(300);

/// How often [`Arrival::wait_pumping`] lets its caller pump messages while it waits.
pub const PUMP_INTERVAL: Duration = Duration::from_millis(25);


/// What `FILEDESCRIPTORW::cFileName` holds: 259 UTF-16 units and the end (`MAX_PATH` is 260).
pub const MAX_NAME_UNITS: usize = 259;

/// One item of the remote drag as the drag's descriptor lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DescriptorEntry {
    /// Relative path with backslashes, each component safe on Windows.
    pub name: String,
    pub is_directory: bool,
    pub size: u64,
}

/// The descriptors of an offer: `(index of the item in the offer, descriptor)` for the folders and files (a link has no
/// counterpart here). An item that cannot be listed — an unsafe path, or a name longer than a descriptor holds
/// (counted in UTF-16 units, as the descriptor stores them, not in the bytes of UTF-8) — makes the whole drag fail: it
/// must not drop some of the files and leave out others without a word.
pub fn descriptor_entries(items: &[FileItem]) -> Result<Vec<(usize, DescriptorEntry)>, String> {
    let mut entries = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let is_directory = match item.kind {
            FileItemKind::File {} => false,
            FileItemKind::Directory {} => true,
            FileItemKind::Symlink { .. } => continue,
        };
        let parts = components(&item.relative_path).ok_or_else(|| format!("Invalid file name: {}", item.relative_path))?;
        let name = parts.iter().map(|part| windows_component(part)).collect::<Vec<_>>().join("\\");
        if name.encode_utf16().count() > MAX_NAME_UNITS {
            return Err(format!("The path is too long for Windows: {}", item.relative_path));
        }
        entries.push((index, DescriptorEntry { name, is_directory, size: item.size }));
    }
    Ok(entries)
}

/// Where the files of a pulled-out drag are, once they have arrived.
pub struct Arrival {
    result: Mutex<Option<Result<Vec<PathBuf>, String>>>,
    signal: Condvar,
}

impl Arrival {
    /// The paths of the items of the offer, by item index.
    pub fn complete(&self, result: Result<Vec<PathBuf>, String>) {
        let mut slot = self.result.lock().expect("arrival");
        if slot.is_none() {
            *slot = Some(result);
            self.signal.notify_all();
        }
    }

    /// Waits for the files (or the failure). Blocks the calling thread.
    pub fn wait(&self, timeout: Duration) -> Result<Vec<PathBuf>, String> {
        let slot = self.result.lock().expect("arrival");
        let (slot, _) = self.signal.wait_timeout_while(slot, timeout, |result| result.is_none()).expect("arrival");
        slot.clone().unwrap_or_else(|| Err("The files did not arrive.".into()))
    }

    /// Like [`Arrival::wait`], but calls `between` about every [`PUMP_INTERVAL`] while it waits, so that a thread which
    /// must keep its message loop alive (the UI thread inside a COM call, W-76) can pump it instead of freezing for
    /// up to `timeout`. `between` returns false to stop waiting (the thread is shutting down). The lock is not held
    /// while `between` runs: what it dispatches may reach [`Arrival::complete`].
    pub fn wait_pumping(&self, timeout: Duration, mut between: impl FnMut() -> bool) -> Result<Vec<PathBuf>, String> {
        let deadline = Instant::now() + timeout;
        let mut slot = self.result.lock().expect("arrival");
        loop {
            if let Some(result) = slot.clone() {
                return result;
            }
            let now = Instant::now();
            if now >= deadline {
                return Err("The files did not arrive.".into());
            }
            let slice = (deadline - now).min(PUMP_INTERVAL);
            (slot, _) = self.signal.wait_timeout_while(slot, slice, |result| result.is_none()).expect("arrival");
            if slot.is_some() {
                continue;
            }
            drop(slot);
            let keeps_waiting = between();
            slot = self.result.lock().expect("arrival");
            if !keeps_waiting && slot.is_none() {
                return Err("Waiting for the files was interrupted.".into());
            }
        }
    }
}

type Registry = HashMap<(u32, u32), Arc<Arrival>>;

static DRAGS: Mutex<Option<Registry>> = Mutex::new(None);

fn with_drags<R>(use_map: impl FnOnce(&mut Registry) -> R) -> R {
    let mut guard = DRAGS.lock().expect("drags");
    use_map(guard.get_or_insert_with(HashMap::new))
}

/// A drag out starts (`connection`'s `drag_id`): the arrival its data object waits on.
pub fn register(connection: u32, drag_id: u32) -> Arc<Arrival> {
    let arrival = Arc::new(Arrival { result: Mutex::new(None), signal: Condvar::new() });
    with_drags(|map| map.insert((connection, drag_id), arrival.clone()));
    arrival
}

/// The drag is over (its data object is gone).
pub fn forget(connection: u32, drag_id: u32) {
    with_drags(|map| map.remove(&(connection, drag_id)));
}

/// The files of the drag are in, or the transfer failed.
pub fn finished(connection: u32, drag_id: u32, result: Result<Vec<PathBuf>, String>) {
    if let Some(arrival) = with_drags(|map| map.get(&(connection, drag_id)).cloned()) {
        arrival.complete(result);
    }
}

/// The connection ended: nothing more arrives for its drags.
pub fn connection_ended(connection: u32) {
    let arrivals: Vec<Arc<Arrival>> = with_drags(|map| map.iter().filter(|((owner, _), _)| *owner == connection).map(|(_, arrival)| arrival.clone()).collect());
    for arrival in arrivals {
        arrival.complete(Err("The connection ended.".into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(path: &str, kind: FileItemKind, size: u64) -> FileItem {
        FileItem { relative_path: path.into(), kind, size, modified_at: None, is_executable: false }
    }

    #[test]
    fn folders_and_files_become_descriptors_with_backslashes_and_safe_names() {
        let items = [
            item("Photos", FileItemKind::Directory {}, 0),
            item("Photos/a:b.png", FileItemKind::File {}, 7),
            item("link", FileItemKind::Symlink { target: "Photos".into() }, 0),
        ];
        assert_eq!(
            descriptor_entries(&items),
            Ok(vec![
                (0, DescriptorEntry { name: "Photos".into(), is_directory: true, size: 0 }),
                (1, DescriptorEntry { name: "Photos\\a_b.png".into(), is_directory: false, size: 7 }),
            ])
        );
    }

    #[test]
    fn the_length_of_a_name_is_counted_in_utf16_units_not_bytes() {
        // R12: 50 + 50 Japanese characters are 305 bytes of UTF-8 but 105 units, which a descriptor holds.
        let long = format!("{}/{}.txt", "あ".repeat(50), "い".repeat(50));
        let entries = descriptor_entries(&[item(&long, FileItemKind::File {}, 1)]).expect("fits");
        assert_eq!(entries[0].1.name.encode_utf16().count(), 105);
        // The boundary: 259 units fit, 260 do not (ASCII, and a character outside the BMP counting for two).
        assert!(descriptor_entries(&[item(&"a".repeat(259), FileItemKind::File {}, 1)]).is_ok());
        assert!(descriptor_entries(&[item(&"a".repeat(260), FileItemKind::File {}, 1)]).is_err());
        let emoji = format!("{}{}", "😀".repeat(129), "a");
        assert!(descriptor_entries(&[item(&emoji, FileItemKind::File {}, 1)]).is_ok(), "259 units");
        assert!(descriptor_entries(&[item(&format!("{emoji}a"), FileItemKind::File {}, 1)]).is_err(), "260 units");
    }

    #[test]
    fn one_item_that_cannot_be_listed_fails_the_whole_drag() {
        let items = [item("fine.txt", FileItemKind::File {}, 1), item(&"a".repeat(300), FileItemKind::File {}, 1)];
        assert!(descriptor_entries(&items).is_err());
        assert!(descriptor_entries(&[item("../escape", FileItemKind::File {}, 1)]).is_err());
        assert!(descriptor_entries(&[item("/absolute", FileItemKind::File {}, 1)]).is_err());
    }

    #[test]
    fn a_waiting_drop_gets_the_files_when_they_arrive() {
        let arrival = register(900, 1);
        let waiting = std::thread::spawn({
            let arrival = arrival.clone();
            move || arrival.wait(Duration::from_secs(5))
        });
        finished(900, 1, Ok(vec![PathBuf::from("a.txt")]));
        assert_eq!(waiting.join().expect("thread"), Ok(vec![PathBuf::from("a.txt")]));
        forget(900, 1);
    }

    #[test]
    fn a_pumping_wait_runs_its_callback_and_returns_when_the_files_arrive() {
        let arrival = register(902, 1);
        let mut pumps = 0;
        let result = arrival.wait_pumping(Duration::from_secs(5), || {
            pumps += 1;
            if pumps == 3 {
                // What a dispatched message would do: complete the arrival from inside the callback (no lock is held).
                finished(902, 1, Ok(vec![PathBuf::from("b.txt")]));
            }
            true
        });
        assert_eq!(result, Ok(vec![PathBuf::from("b.txt")]));
        assert_eq!(pumps, 3);
        forget(902, 1);
    }

    #[test]
    fn a_pumping_wait_stops_when_the_callback_says_so_or_the_time_is_up() {
        let arrival = register(903, 1);
        assert_eq!(arrival.wait_pumping(Duration::from_secs(5), || false), Err("Waiting for the files was interrupted.".into()));
        assert_eq!(arrival.wait_pumping(Duration::from_millis(60), || true), Err("The files did not arrive.".into()));
        // A result that is already in is returned without pumping at all.
        finished(903, 1, Ok(Vec::new()));
        assert_eq!(arrival.wait_pumping(Duration::from_secs(1), || panic!("no pump needed")), Ok(Vec::new()));
        forget(903, 1);
    }

    #[test]
    fn nothing_arriving_is_a_failure_and_the_first_result_stays() {
        let arrival = register(901, 1);
        assert!(arrival.wait(Duration::from_millis(10)).is_err());
        finished(901, 1, Err("no".into()));
        finished(901, 1, Ok(Vec::new()));
        assert_eq!(arrival.wait(Duration::from_secs(1)), Err("no".into()));
        connection_ended(901);
        forget(901, 1);
    }
}
