//! `DMFileTransfer`: file transfer by drag and drop (protocol 16). Path checks, the flow-control window, the manifest
//! and sender of the files to offer, and the receiver that writes accepted files into a folder. Pure `std`, so it is
//! tested on the Mac too; names are made fit for Windows on request (`Rules::windows_names`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use dm_protocol::files::{MAX_CHUNK_SIZE, MAX_ITEMS, MAX_PATH_COMPONENTS};
use dm_protocol::{FileItem, FileItemKind, FileOffer, FilePacket};
use unicode_normalization::UnicodeNormalization;

/// The receiver acknowledges about this many bytes at a time (and at the end). Never more than the sender's smallest
/// window (`TransferWindow::MINIMUM_LIMIT`): a sender that has filled a shrunken window waits for an acknowledgement,
/// and one that is not due until more has arrived would wait for ever.
pub const ACKNOWLEDGEMENT_INTERVAL: u64 = 16 << 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    EmptyPath,
    UnsafePath(String),
    UnsafeLink(String),
    Duplicate(String),
    TooManyItems,
    SizeMismatch,
    UnexpectedPacket,
    NothingToSend,
    Io(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPath | Self::UnsafePath(_) | Self::UnsafeLink(_) | Self::Duplicate(_) | Self::SizeMismatch => {
                write!(f, "Invalid file list")
            }
            Self::TooManyItems => write!(f, "Too many files"),
            Self::UnexpectedPacket => write!(f, "Unexpected data"),
            Self::NothingToSend => write!(f, "Nothing to send"),
            Self::Io(text) => write!(f, "{text}"),
        }
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// The components of a relative path, or `None` when it is empty, absolute, or has an empty, `.` or `..` component,
/// a NUL or a backslash. Components are NFC normalized, as macOS stores them.
pub fn components(path: &str) -> Option<Vec<String>> {
    if path.is_empty() || path.starts_with('/') {
        return None;
    }
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() > MAX_PATH_COMPONENTS {
        return None;
    }
    if parts.iter().any(|part| part.is_empty() || *part == "." || *part == ".." || part.contains(['\0', '\\'])) {
        return None;
    }
    Some(parts.into_iter().map(|part| part.nfc().collect()).collect())
}

/// Whether a link at `path` pointing at `target` stays inside the transferred tree (and its first folder).
pub fn is_safe_link(target: &str, path: &[String]) -> bool {
    if target.is_empty() || target.starts_with('/') || target.contains('\0') {
        return false;
    }
    let mut depth = path.len() as isize - 1;
    if depth < 1 {
        return false;
    }
    for part in target.split('/').filter(|part| !part.is_empty()) {
        match part {
            "." => {}
            ".." => {
                depth -= 1;
                if depth < 1 {
                    return false;
                }
            }
            _ => depth += 1,
        }
    }
    true
}

/// Follows the link at `path` the way the file system would, through the other links of the offer, and says whether
/// it stays inside its first folder. `is_safe_link` counts `..` as plain text, which only holds while every folder on
/// the way is a real one; a link to a link's parent (`a/l2 -> b/l1/..`, `a/b/l1 -> ..`) climbs higher. `links` maps the
/// links' paths (lower case) to their targets. Loops and very long chains do not count as safe.
fn stays_inside(target: &str, path: &[String], links: &HashMap<String, String>) -> bool {
    fn steps(target: &str) -> Vec<String> {
        target.split('/').filter(|step| !step.is_empty() && *step != ".").map(|step| step.nfc().collect()).collect()
    }
    let mut directory: Vec<String> = path[..path.len() - 1].to_vec();
    let mut pending: Vec<String> = steps(target).into_iter().rev().collect();
    let mut hops = 0;
    while let Some(step) = pending.pop() {
        if step == ".." {
            // Leaving the first folder is leaving the tree.
            if directory.len() <= 1 {
                return false;
            }
            directory.pop();
            continue;
        }
        directory.push(step);
        if let Some(next) = links.get(&directory.join("/").to_lowercase()) {
            hops += 1;
            if hops > 40 || next.starts_with('/') {
                return false;
            }
            directory.pop();
            pending.extend(steps(next).into_iter().rev());
        }
    }
    true
}

/// Indexes of the links in `items` (with their `components`) that lead out of the tree.
fn escaping_links(items: &[FileItem], components: &[Vec<String>]) -> Vec<usize> {
    let links: HashMap<String, String> = items
        .iter()
        .zip(components)
        .filter_map(|(item, parts)| match &item.kind {
            FileItemKind::Symlink { target } => Some((parts.join("/").to_lowercase(), target.clone())),
            _ => None,
        })
        .collect();
    if links.is_empty() {
        return Vec::new();
    }
    (0..items.len())
        .filter(|&index| match &items[index].kind {
            FileItemKind::Symlink { target } => !stays_inside(target, &components[index], &links),
            _ => false,
        })
        .collect()
}

/// Validates an offer as a whole and returns each item's components.
///
/// No item may lie below a link of the offer, so nothing is written through a link, and every link, followed through
/// the others as the file system does, must stay inside its first folder.
pub fn validate(offer: &FileOffer) -> Result<Vec<Vec<String>>, Failure> {
    if offer.items.len() > MAX_ITEMS {
        return Err(Failure::TooManyItems);
    }
    let mut seen = HashSet::new();
    let mut total: u64 = 0;
    let mut result = Vec::with_capacity(offer.items.len());
    for item in &offer.items {
        let Some(parts) = components(&item.relative_path) else {
            return Err(if item.relative_path.is_empty() {
                Failure::EmptyPath
            } else {
                Failure::UnsafePath(item.relative_path.clone())
            });
        };
        if let FileItemKind::Symlink { target } = &item.kind
            && (target.is_empty() || target.starts_with('/') || target.contains('\0'))
        {
            return Err(Failure::UnsafeLink(item.relative_path.clone()));
        }
        if !seen.insert(parts.join("/").to_lowercase()) {
            return Err(Failure::Duplicate(item.relative_path.clone()));
        }
        if item.is_file() {
            total = total.checked_add(item.size).ok_or(Failure::SizeMismatch)?;
        }
        result.push(parts);
    }
    if total != offer.total_bytes {
        return Err(Failure::SizeMismatch);
    }
    let links: HashSet<String> = offer
        .items
        .iter()
        .zip(&result)
        .filter(|(item, _)| matches!(item.kind, FileItemKind::Symlink { .. }))
        .map(|(_, parts)| parts.join("/").to_lowercase())
        .collect();
    if !links.is_empty() {
        for (item, parts) in offer.items.iter().zip(&result) {
            if (1..parts.len()).any(|length| links.contains(&parts[..length].join("/").to_lowercase())) {
                return Err(Failure::UnsafePath(item.relative_path.clone()));
            }
        }
        if let Some(&index) = escaping_links(&offer.items, &result).first() {
            return Err(Failure::UnsafeLink(offer.items[index].relative_path.clone()));
        }
    }
    Ok(result)
}

/// A name Windows accepts: forbidden characters become `_`, trailing spaces and dots go, reserved device names get a
/// leading `_`.
pub fn windows_component(name: &str) -> String {
    let mut text: String =
        name.chars().map(|c| if c < ' ' || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    while text.ends_with(' ') || text.ends_with('.') {
        text.pop();
    }
    if text.is_empty() {
        text.push('_');
    }
    let stem = text.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let is_numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|digit| matches!(digit.as_bytes(), [b'1'..=b'9']))
    };
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || is_numbered("COM") || is_numbered("LPT") {
        text.insert(0, '_');
    }
    text
}

/// How many bytes of a transfer may be on their way at once. Video shares the connection, so the window keeps a
/// transfer from queueing frames behind it: it grows while acknowledgements come back as fast as they ever did and is
/// halved when they get slower.
#[derive(Clone, Debug, PartialEq)]
pub struct TransferWindow {
    limit: usize,
    smallest_round_trip: Option<f64>,
    is_slow_start: bool,
    last_decrease: f64,
}

impl TransferWindow {
    // Measured in spike S18 (2026-11-01): a 128 KiB floor queued 40–80 ms of file data on a 1.7–3 MB/s link, in front of
    // the video's acknowledgements and the input. The floor is two chunks now.
    /// Bytes per file packet; the receiver takes up to `MAX_CHUNK_SIZE`.
    pub const CHUNK_SIZE: usize = 16 << 10;
    pub const INITIAL_LIMIT: usize = 128 << 10;
    pub const MINIMUM_LIMIT: usize = 32 << 10;
    pub const MAXIMUM_LIMIT: usize = 8 << 20;
    /// Round trips this many seconds above the best seen mean that the data is queueing.
    pub const QUEUEING_THRESHOLD: f64 = 0.020;

    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.clamp(Self::MINIMUM_LIMIT, Self::MAXIMUM_LIMIT),
            smallest_round_trip: None,
            is_slow_start: true,
            last_decrease: f64::NEG_INFINITY,
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    /// An acknowledgement of `bytes` came `round_trip` seconds after the data was sent; `now` is any monotonic clock.
    pub fn acknowledged(&mut self, bytes: usize, round_trip: f64, now: f64) {
        let smallest = self.smallest_round_trip.map_or(round_trip, |smallest| smallest.min(round_trip));
        self.smallest_round_trip = Some(smallest);
        if round_trip > smallest + Self::QUEUEING_THRESHOLD {
            self.is_slow_start = false;
            // Once per round trip: the acknowledgements of the queue we already had would halve it again.
            if now - self.last_decrease >= round_trip {
                self.last_decrease = now;
                self.limit = (self.limit / 2).max(Self::MINIMUM_LIMIT);
            }
        } else if self.is_slow_start {
            self.limit = (self.limit + bytes).min(Self::MAXIMUM_LIMIT);
        } else {
            self.limit = (self.limit + Self::CHUNK_SIZE).min(Self::MAXIMUM_LIMIT);
        }
    }

    pub fn allows(&self, in_flight: usize) -> bool {
        in_flight < self.limit
    }
}

impl Default for TransferWindow {
    fn default() -> Self {
        Self::new(Self::INITIAL_LIMIT)
    }
}

/// What differs between the machines receiving files.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    /// Rename what Windows cannot store (`windows_component`).
    pub windows_names: bool,
    /// Create symbolic links; Windows skips them.
    pub creates_links: bool,
}

impl Rules {
    pub const fn for_this_machine() -> Self {
        Self { windows_names: cfg!(windows), creates_links: cfg!(unix) }
    }
}

/// Writes the files of an accepted offer into `root`, which must exist. Not thread safe. Nothing the peer names can
/// leave `root` (see `components`).
pub struct Receiver {
    offer: FileOffer,
    root: PathBuf,
    paths: Vec<PathBuf>,
    file_items: Vec<usize>,
    cursor: usize,
    offset_in_file: u64,
    file: Option<File>,
    received: u64,
    last_acknowledged: u64,
    top_level: Vec<PathBuf>,
}

impl Receiver {
    /// Validates `offer` and makes its folders, empty files and links under `root`.
    pub fn new(offer: FileOffer, root: &Path, rules: Rules) -> Result<Self, Failure> {
        let parts = validate(&offer)?;
        let finals = final_names(&parts, rules.windows_names);
        let paths: Vec<PathBuf> = finals.iter().map(|parts| parts.iter().fold(root.to_path_buf(), |p, c| p.join(c))).collect();
        let mut top_level: Vec<PathBuf> = Vec::new();
        for (parts, _) in finals.iter().zip(&paths) {
            let top = root.join(&parts[0]);
            if !top_level.contains(&top) {
                top_level.push(top);
            }
        }
        let file_items = (0..offer.items.len()).filter(|&i| offer.items[i].is_file() && offer.items[i].size > 0).collect();
        let receiver = Self {
            root: root.to_path_buf(),
            paths,
            file_items,
            cursor: 0,
            offset_in_file: 0,
            file: None,
            received: 0,
            last_acknowledged: 0,
            top_level,
            offer,
        };
        receiver.create_entries(rules)?;
        Ok(receiver)
    }

    /// Links last: nothing is made or written below a link (`validate` refuses such paths), and the links cannot send
    /// an earlier step anywhere else.
    fn create_entries(&self, rules: Rules) -> Result<(), Failure> {
        for (item, path) in self.offer.items.iter().zip(&self.paths) {
            match &item.kind {
                FileItemKind::Directory {} => fs::create_dir_all(path)?,
                FileItemKind::File {} => {
                    if let Some(parent) = path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    File::create(path)?;
                    if item.size == 0 {
                        apply_attributes(item, path);
                    }
                }
                FileItemKind::Symlink { .. } => {}
            }
        }
        for (item, path) in self.offer.items.iter().zip(&self.paths) {
            let FileItemKind::Symlink { target } = &item.kind else { continue };
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            if rules.creates_links {
                #[cfg(unix)]
                std::os::unix::fs::symlink(target, path)?;
                #[cfg(not(unix))]
                let _ = target;
            }
        }
        Ok(())
    }

    pub fn offer(&self) -> &FileOffer {
        &self.offer
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where each item of the offer is on this machine (the names this machine gave them), by item index.
    pub fn item_paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub fn received_bytes(&self) -> u64 {
        self.received
    }

    pub fn is_complete(&self) -> bool {
        self.received == self.offer.total_bytes
    }

    /// Writes one packet. Returns true when the sender should be told how much has arrived.
    pub fn receive(&mut self, packet: &FilePacket) -> Result<bool, Failure> {
        if packet.transfer_id != self.offer.transfer_id
            || self.cursor >= self.file_items.len()
            || packet.data.is_empty()
            || packet.data.len() > MAX_CHUNK_SIZE
        {
            return Err(Failure::UnexpectedPacket);
        }
        let index = self.file_items[self.cursor];
        let item = &self.offer.items[index];
        let count = packet.data.len() as u64;
        if packet.item_index as usize != index || packet.offset != self.offset_in_file || self.offset_in_file + count > item.size
        {
            return Err(Failure::UnexpectedPacket);
        }
        if self.file.is_none() {
            self.file = Some(fs::OpenOptions::new().write(true).open(&self.paths[index])?);
        }
        if let Some(file) = &mut self.file {
            file.write_all(&packet.data)?;
        }
        self.offset_in_file += count;
        self.received += count;
        if self.offset_in_file == item.size {
            self.file = None;
            self.offset_in_file = 0;
            self.cursor += 1;
            apply_attributes(item, &self.paths[index]);
        }
        if self.is_complete() || self.received - self.last_acknowledged >= ACKNOWLEDGEMENT_INTERVAL {
            self.last_acknowledged = self.received;
            return Ok(true);
        }
        Ok(false)
    }

    /// Call once complete: dates the folders again (writing into them changed their dates). Returns the top-level items
    /// in the order they were offered.
    pub fn finish(&mut self) -> Vec<PathBuf> {
        #[cfg(unix)]
        for (item, path) in self.offer.items.iter().zip(&self.paths).rev() {
            if let (FileItemKind::Directory {}, Some(seconds)) = (&item.kind, item.modified_at) {
                set_modified(path, seconds);
            }
        }
        self.top_level.clone()
    }

    /// Closes the open file and removes everything received.
    pub fn abort(&mut self) {
        self.file = None;
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The names the items get on this machine: renamed for Windows if asked, and distinct among siblings.
fn final_names(parts: &[Vec<String>], windows_names: bool) -> Vec<Vec<String>> {
    let mut taken: HashMap<String, HashSet<String>> = HashMap::new();
    let mut by_prefix: HashMap<String, String> = HashMap::new();
    parts
        .iter()
        .map(|components| {
            let mut parent = String::new();
            let mut names = Vec::with_capacity(components.len());
            for index in 0..components.len() {
                let key = components[..=index].join("/").to_lowercase();
                let name = by_prefix.get(&key).cloned().unwrap_or_else(|| {
                    let base = if windows_names { windows_component(&components[index]) } else { components[index].clone() };
                    let siblings = taken.entry(parent.clone()).or_default();
                    let mut candidate = base.clone();
                    let mut number = 2;
                    while !siblings.insert(candidate.to_lowercase()) {
                        candidate = format!("{base} {number}");
                        number += 1;
                    }
                    by_prefix.insert(key, candidate.clone());
                    candidate
                });
                parent = format!("{parent}/{}", name.to_lowercase());
                names.push(name);
            }
            names
        })
        .collect()
}

fn apply_attributes(item: &FileItem, path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if item.is_executable { 0o755 } else { 0o644 };
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    if let Some(seconds) = item.modified_at {
        set_modified(path, seconds);
    }
}

fn set_modified(path: &Path, seconds: i64) {
    let time = if seconds >= 0 { UNIX_EPOCH + Duration::from_secs(seconds as u64) } else { UNIX_EPOCH };
    if let Ok(file) = File::options().write(true).open(path).or_else(|_| File::open(path)) {
        let _ = file.set_modified(time);
    }
}

/// The files a sender offers: what `FileOffer` announces and where each file's bytes come from.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub items: Vec<FileItem>,
    /// `(item index, path)` of the regular files that have data, in item order.
    pub sources: Vec<(usize, PathBuf)>,
    pub total_bytes: u64,
}

impl Manifest {
    /// Lists `paths` and everything below the directories among them. Folders go before their contents; links that
    /// would leave the tree are skipped (Windows has none).
    pub fn build(paths: &[PathBuf]) -> Result<Self, Failure> {
        let mut manifest = Self { items: Vec::new(), sources: Vec::new(), total_bytes: 0 };
        let mut taken = HashSet::new();
        for path in paths {
            let name = path.file_name().map(|name| name.to_string_lossy().nfc().collect::<String>()).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let name = unique_name(&name, &mut taken);
            manifest.add(path, &[name])?;
        }
        manifest.drop_escaping_links();
        if manifest.items.is_empty() {
            return Err(Failure::NothingToSend);
        }
        Ok(manifest)
    }

    /// Removes the links that would lead out of the offered tree when followed through the others (absolute links, and
    /// links to places above the dragged folder, are not sent). Links have no data, so no source needs to move.
    fn drop_escaping_links(&mut self) {
        let components: Vec<Vec<String>> =
            self.items.iter().map(|item| components(&item.relative_path).unwrap_or_default()).collect();
        let escaping: HashSet<usize> = escaping_links(&self.items, &components).into_iter().collect();
        if escaping.is_empty() {
            return;
        }
        let mut new_index = HashMap::new();
        let mut kept = Vec::new();
        for (index, item) in std::mem::take(&mut self.items).into_iter().enumerate() {
            if !escaping.contains(&index) {
                new_index.insert(index, kept.len());
                kept.push(item);
            }
        }
        self.sources = std::mem::take(&mut self.sources)
            .into_iter()
            .filter_map(|(index, path)| new_index.get(&index).map(|&index| (index, path)))
            .collect();
        self.items = kept;
    }

    fn add(&mut self, path: &Path, parts: &[String]) -> Result<(), Failure> {
        if self.items.len() >= MAX_ITEMS {
            return Err(Failure::TooManyItems);
        }
        if parts.len() > MAX_PATH_COMPONENTS {
            return Ok(());
        }
        let metadata = fs::symlink_metadata(path)?;
        let relative_path = parts.join("/");
        let modified_at = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64);
        if metadata.file_type().is_symlink() {
            #[cfg(unix)]
            if let Ok(target) = fs::read_link(path) {
                let target = target.to_string_lossy().into_owned();
                // Links that lead out of the tree are dropped afterwards, once all links are known.
                if !target.starts_with('/') {
                    self.items.push(FileItem {
                        relative_path,
                        kind: FileItemKind::Symlink { target },
                        size: 0,
                        modified_at,
                        is_executable: false,
                    });
                }
            }
        } else if metadata.is_dir() {
            self.items.push(FileItem {
                relative_path,
                kind: FileItemKind::Directory {},
                size: 0,
                modified_at,
                is_executable: false,
            });
            let mut children: Vec<String> = fs::read_dir(path)?
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name != ".DS_Store")
                .collect();
            children.sort();
            for child in children {
                let mut next = parts.to_vec();
                next.push(child.nfc().collect());
                self.add(&path.join(&child), &next)?;
            }
        } else {
            let size = metadata.len();
            if size > 0 {
                self.sources.push((self.items.len(), path.to_path_buf()));
            }
            #[cfg(unix)]
            let is_executable = {
                use std::os::unix::fs::PermissionsExt;
                metadata.permissions().mode() & 0o111 != 0
            };
            #[cfg(not(unix))]
            let is_executable = false;
            self.items.push(FileItem { relative_path, kind: FileItemKind::File {}, size, modified_at, is_executable });
            self.total_bytes += size;
        }
        Ok(())
    }
}

/// Moves `paths` into `folder` (made if missing), giving each a name that is free there (`name 2`, as Explorer does).
/// Reservations use exclusive creation (`create_new` / `create_dir`) so concurrent callers cannot claim the same name.
/// Returns the new paths. A move across volumes copies and then removes.
pub fn move_into(paths: &[PathBuf], folder: &Path) -> Result<Vec<PathBuf>, Failure> {
    fs::create_dir_all(folder)?;
    paths.iter().map(|path| move_one(path, folder)).collect()
}

struct Reserved<'a> {
    path: &'a Path,
    is_dir: bool,
    armed: bool,
}

impl Drop for Reserved<'_> {
    fn drop(&mut self) {
        if self.armed {
            let _ = if self.is_dir { fs::remove_dir_all(self.path) } else { fs::remove_file(self.path) };
        }
    }
}

fn candidate_path(folder: &Path, name: &str, number: usize) -> PathBuf {
    if number < 2 {
        return folder.join(name);
    }
    folder.join(match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem} {number}.{extension}"),
        _ => format!("{name} {number}"),
    })
}

fn reserve_destination(folder: &Path, name: &str, is_dir: bool) -> Result<PathBuf, Failure> {
    let mut number = 1;
    loop {
        let candidate = candidate_path(folder, name, number);
        number += 1;
        if candidate.symlink_metadata().is_ok() {
            continue;
        }
        let created = if is_dir { fs::create_dir(&candidate) } else { OpenOptions::new().write(true).create_new(true).open(&candidate).map(|_| ()) };
        match created {
            Ok(()) => return Ok(candidate),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

fn move_one(path: &Path, folder: &Path) -> Result<PathBuf, Failure> {
    let is_dir = path.symlink_metadata()?.is_dir();
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let candidate = reserve_destination(folder, &name, is_dir)?;
    let mut guard = Reserved { path: &candidate, is_dir, armed: true };
    if is_dir {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let target = candidate.join(entry.file_name());
            let entry_path = entry.path();
            if fs::rename(&entry_path, &target).is_err() {
                copy_recursively(&entry_path, &target)?;
                if entry_path.symlink_metadata()?.is_dir() {
                    fs::remove_dir_all(&entry_path)?;
                } else {
                    fs::remove_file(&entry_path)?;
                }
            }
        }
        fs::remove_dir(path)?;
    } else if fs::rename(path, &candidate).is_err() {
        fs::copy(path, &candidate)?;
        fs::remove_file(path)?;
    }
    guard.armed = false;
    drop(guard);
    Ok(candidate)
}

fn copy_recursively(from: &Path, to: &Path) -> Result<(), Failure> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_recursively(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else {
        fs::copy(from, to)?;
    }
    Ok(())
}

/// `name`, or `name 2`, `name 3` … when taken.
fn unique_name(name: &str, taken: &mut HashSet<String>) -> String {
    let mut candidate = name.to_string();
    let mut number = 2;
    while !taken.insert(candidate.to_lowercase()) {
        candidate = match name.rsplit_once('.') {
            Some((stem, extension)) if !stem.is_empty() => format!("{stem} {number}.{extension}"),
            _ => format!("{name} {number}"),
        };
        number += 1;
    }
    candidate
}

/// Reads the files of a `Manifest` as `FilePacket`s, no faster than the acknowledgements allow.
pub struct Sender {
    transfer_id: u32,
    manifest: Manifest,
    window: TransferWindow,
    source_index: usize,
    file: Option<File>,
    offset_in_file: u64,
    sent: u64,
    acknowledged: u64,
    log: VecDeque<(u64, f64)>,
}

impl Sender {
    pub fn new(transfer_id: u32, manifest: Manifest) -> Self {
        Self::with_window(transfer_id, manifest, TransferWindow::default())
    }

    pub fn with_window(transfer_id: u32, manifest: Manifest, window: TransferWindow) -> Self {
        Self {
            transfer_id,
            manifest,
            window,
            source_index: 0,
            file: None,
            offset_in_file: 0,
            sent: 0,
            acknowledged: 0,
            log: VecDeque::new(),
        }
    }

    pub fn sent_bytes(&self) -> u64 {
        self.sent
    }

    pub fn acknowledged_bytes(&self) -> u64 {
        self.acknowledged
    }

    pub fn total_bytes(&self) -> u64 {
        self.manifest.total_bytes
    }

    /// Whether another packet may go out: data is left and the window has room.
    pub fn can_send(&self) -> bool {
        self.source_index < self.manifest.sources.len() && self.window.allows((self.sent - self.acknowledged) as usize)
    }

    /// The next chunk. Call only while `can_send`. `now` is any monotonic clock, in seconds.
    pub fn next_packet(&mut self, now: f64) -> Result<FilePacket, Failure> {
        let (item_index, path) = &self.manifest.sources[self.source_index];
        let size = self.manifest.items[*item_index].size;
        if self.file.is_none() {
            self.file = Some(File::open(path)?);
            self.offset_in_file = 0;
        }
        let count = (size - self.offset_in_file).min(TransferWindow::CHUNK_SIZE as u64) as usize;
        let mut data = vec![0; count];
        let file = self.file.as_mut().expect("opened above");
        file.read_exact(&mut data).map_err(|_| {
            Failure::Io(format!("{} changed while it was being sent", self.manifest.items[*item_index].relative_path))
        })?;
        let packet = FilePacket {
            transfer_id: self.transfer_id,
            item_index: *item_index as u32,
            offset: self.offset_in_file,
            data,
        };
        self.offset_in_file += count as u64;
        self.sent += count as u64;
        self.log.push_back((self.sent, now));
        if self.offset_in_file >= size {
            self.file = None;
            self.source_index += 1;
        }
        Ok(packet)
    }

    /// The receiver has `received` bytes of the transfer.
    pub fn acknowledge(&mut self, received: u64, now: f64) {
        if received <= self.acknowledged || received > self.sent {
            return;
        }
        let mut newest = None;
        while let Some(&(end, time)) = self.log.front() {
            if end > received {
                break;
            }
            newest = Some(time);
            self.log.pop_front();
        }
        if let Some(time) = newest {
            self.window.acknowledged((received - self.acknowledged) as usize, now - time, now);
        }
        self.acknowledged = received;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_protocol::FilePurpose;

    fn offer(items: Vec<FileItem>) -> FileOffer {
        let total_bytes = items.iter().filter(|item| item.is_file()).map(|item| item.size).sum();
        FileOffer { transfer_id: 1, items, total_bytes, purpose: FilePurpose::Save {} }
    }

    fn file(path: &str, size: u64) -> FileItem {
        FileItem { relative_path: path.into(), kind: FileItemKind::File {}, size, modified_at: None, is_executable: false }
    }

    fn directory(path: &str) -> FileItem {
        FileItem { relative_path: path.into(), kind: FileItemKind::Directory {}, size: 0, modified_at: None, is_executable: false }
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let nanos = std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let path = std::env::temp_dir().join(format!("dm-core-{name}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn refuses_unsafe_paths() {
        for path in ["", "/etc/passwd", "a/../b", "..", "a//b", "a/./b", "a\\b", "a/\0", "a/"] {
            assert_eq!(components(path), None, "{path:?}");
        }
        let deep = vec!["a"; MAX_PATH_COMPONENTS + 1].join("/");
        assert_eq!(components(&deep), None);
    }

    #[test]
    fn accepts_normal_paths_and_normalizes_unicode() {
        assert_eq!(components("資料/メモ.txt"), Some(vec!["資料".into(), "メモ.txt".into()]));
        assert_eq!(components("か\u{3099}"), Some(vec!["\u{304C}".into()]));
    }

    #[test]
    fn links_stay_inside_the_tree() {
        let path = |parts: &[&str]| parts.iter().map(|part| part.to_string()).collect::<Vec<_>>();
        assert!(is_safe_link("x", &path(&["dir", "link"])));
        assert!(is_safe_link("sub/x", &path(&["dir", "link"])));
        assert!(!is_safe_link("../x", &path(&["dir", "link"])));
        assert!(!is_safe_link("/etc", &path(&["dir", "link"])));
        assert!(!is_safe_link("x", &path(&["link"])));
        assert!(is_safe_link("../x", &path(&["a", "b", "link"])));
        assert!(!is_safe_link("../../x", &path(&["a", "b", "link"])));
        assert!(!is_safe_link("", &path(&["dir", "link"])));
    }

    #[test]
    fn validates_offers() {
        assert!(validate(&offer(vec![directory("d"), file("d/f", 3)])).is_ok());
        assert_eq!(validate(&offer(vec![directory("a"), directory("A")])), Err(Failure::Duplicate("A".into())));
        let mut wrong = offer(vec![file("f", 3)]);
        wrong.total_bytes = 4;
        assert_eq!(validate(&wrong), Err(Failure::SizeMismatch));
        wrong.items = vec![file("f", u64::MAX), file("g", 2)];
        assert_eq!(validate(&wrong), Err(Failure::SizeMismatch));
        let link = FileItem {
            kind: FileItemKind::Symlink { target: "../../x".into() },
            ..directory("d/l")
        };
        assert_eq!(validate(&offer(vec![directory("d"), link])), Err(Failure::UnsafeLink("d/l".into())));
        assert_eq!(validate(&offer(vec![directory("../x")])), Err(Failure::UnsafePath("../x".into())));
    }

    #[test]
    fn refuses_links_chained_out_of_the_tree() {
        let link = |path: &str, target: &str| FileItem {
            kind: FileItemKind::Symlink { target: target.into() },
            ..directory(path)
        };
        let folders = || vec![directory("a"), directory("a/b")];
        let with = |extra: Vec<FileItem>| offer([folders(), extra].concat());
        // a/b/l1 -> a, a/l2 -> "b/l1/.." (really the folder above a), and files written through the links.
        assert_eq!(
            validate(&with(vec![link("a/b/l1", ".."), link("a/l2", "b/l1/..")])),
            Err(Failure::UnsafeLink("a/l2".into()))
        );
        assert_eq!(
            validate(&with(vec![link("a/b/l1", ".."), file("a/b/l1/x", 1)])),
            Err(Failure::UnsafePath("a/b/l1/x".into()))
        );
        assert_eq!(
            validate(&with(vec![link("a/l2", "b"), directory("a/l2/x")])),
            Err(Failure::UnsafePath("a/l2/x".into()))
        );
        // A link to a link is harmless: each hop stays inside.
        assert!(validate(&with(vec![link("a/b/l1", ".."), link("a/l3", "b/l1")])).is_ok());
        // Loops are refused: they lead nowhere.
        assert_eq!(
            validate(&with(vec![link("a/x", "y"), link("a/y", "x")])),
            Err(Failure::UnsafeLink("a/x".into()))
        );
    }

    #[test]
    fn accepts_the_links_of_a_framework() {
        let link = |path: &str, target: &str| FileItem {
            kind: FileItemKind::Symlink { target: target.into() },
            ..directory(path)
        };
        // Versions/Current -> A and Resources -> Versions/Current/Resources: the second goes through the first.
        let base = "App.app/Contents/Frameworks/F.framework";
        let items = vec![
            directory("App.app"),
            directory("App.app/Contents"),
            directory("App.app/Contents/Frameworks"),
            directory(base),
            directory(&format!("{base}/Versions")),
            directory(&format!("{base}/Versions/A")),
            directory(&format!("{base}/Versions/A/Resources")),
            file(&format!("{base}/Versions/A/F"), 4),
            link(&format!("{base}/Versions/Current"), "A"),
            link(&format!("{base}/Resources"), "Versions/Current/Resources"),
            link(&format!("{base}/F"), "Versions/Current/F"),
        ];
        assert!(validate(&offer(items)).is_ok());
    }

    #[test]
    fn transfer_completes_with_the_smallest_window() {
        assert!(ACKNOWLEDGEMENT_INTERVAL <= TransferWindow::MINIMUM_LIMIT as u64);
        let scratch = Scratch::new("small");
        let path = scratch.0.join("big.bin");
        fs::write(&path, (0..2_000_000u32).map(|i| (i % 251) as u8).collect::<Vec<_>>()).unwrap();
        let manifest = Manifest::build(&[path]).unwrap();
        let offer = FileOffer {
            transfer_id: 5,
            items: manifest.items.clone(),
            total_bytes: manifest.total_bytes,
            purpose: dm_protocol::FilePurpose::Save {},
        };
        let staging = scratch.0.join("in");
        fs::create_dir_all(&staging).unwrap();
        let mut receiver = Receiver::new(offer, &staging, Rules::for_this_machine()).unwrap();
        let mut sender = Sender::with_window(5, manifest, TransferWindow::new(TransferWindow::MINIMUM_LIMIT));
        let mut now = 0.0;
        while !receiver.is_complete() {
            let mut sent = Vec::new();
            while sender.can_send() {
                sent.push(sender.next_packet(now).unwrap());
            }
            assert!(!sent.is_empty(), "the sender stalled");
            for packet in sent {
                if receiver.receive(&packet).unwrap() {
                    // Every round trip looks late, so the window keeps being halved to its minimum.
                    now += 0.25;
                    sender.acknowledge(receiver.received_bytes(), now);
                }
            }
        }
    }

    #[test]
    fn links_of_a_bundle_survive_and_escaping_ones_are_left_out() {
        let scratch = Scratch::new("bundle");
        let framework = scratch.0.join("App.app/Contents/Frameworks/F.framework");
        fs::create_dir_all(framework.join("Versions/A/Resources")).unwrap();
        fs::write(framework.join("Versions/A/F"), "x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink("A", framework.join("Versions/Current")).unwrap();
            symlink("Versions/Current/Resources", framework.join("Resources")).unwrap();
            symlink("../../../../../../..", framework.join("Up")).unwrap();
            symlink("/usr/bin", framework.join("Abs")).unwrap();
        }
        let manifest = Manifest::build(&[scratch.0.join("App.app")]).unwrap();
        let paths: HashSet<&str> = manifest.items.iter().map(|item| item.relative_path.as_str()).collect();
        let base = "App.app/Contents/Frameworks/F.framework";
        #[cfg(unix)]
        {
            assert!(paths.contains(format!("{base}/Resources").as_str()));
            assert!(paths.contains(format!("{base}/Versions/Current").as_str()));
        }
        assert!(!paths.contains(format!("{base}/Up").as_str()));
        assert!(!paths.contains(format!("{base}/Abs").as_str()));
        let offer = FileOffer {
            transfer_id: 1,
            items: manifest.items.clone(),
            total_bytes: manifest.total_bytes,
            purpose: dm_protocol::FilePurpose::Save {},
        };
        assert!(validate(&offer).is_ok());
    }

    #[test]
    fn receiver_writes_nothing_outside_its_folder_for_chained_links() {
        let scratch = Scratch::new("chain");
        let staging = scratch.0.join("in");
        fs::create_dir_all(&staging).unwrap();
        let link = |path: &str, target: &str| FileItem {
            kind: FileItemKind::Symlink { target: target.into() },
            ..directory(path)
        };
        let items = vec![
            directory("a"),
            directory("a/b"),
            link("a/b/l1", ".."),
            link("a/l2", "b/l1/.."),
            file("a/l2/evil", 0),
        ];
        assert!(Receiver::new(offer(items), &staging, Rules::for_this_machine()).is_err());
        assert_eq!(fs::read_dir(&staging).unwrap().count(), 0);
        assert!(!scratch.0.join("evil").exists());
    }

    #[test]
    fn makes_names_fit_for_windows() {
        assert_eq!(windows_component("a:b?.txt"), "a_b_.txt");
        assert_eq!(windows_component("name. "), "name");
        assert_eq!(windows_component("CON"), "_CON");
        assert_eq!(windows_component("con.txt"), "_con.txt");
        assert_eq!(windows_component("COM1"), "_COM1");
        assert_eq!(windows_component("COM10"), "COM10");
        assert_eq!(windows_component("..."), "_");
        assert_eq!(windows_component("資料"), "資料");
    }

    #[test]
    fn renamed_siblings_stay_distinct_and_keep_their_folders_together() {
        let names = final_names(
            &[vec!["a:b".into()], vec!["a:b".into(), "x".into()], vec!["a_b".into()], vec!["a_b".into(), "y".into()]],
            true,
        );
        assert_eq!(names[0], ["a_b"]);
        assert_eq!(names[1], ["a_b", "x"]);
        assert_eq!(names[2], ["a_b 2"]);
        assert_eq!(names[3], ["a_b 2", "y"]);
    }

    #[test]
    fn window_grows_then_halves_once_per_round_trip() {
        let mut window = TransferWindow::default();
        window.acknowledged(256 << 10, 0.020, 1.0);
        assert_eq!(window.limit(), TransferWindow::INITIAL_LIMIT + (256 << 10));
        let mut window = TransferWindow::new(4 << 20);
        window.acknowledged(1, 0.020, 1.0);
        let before = window.limit();
        window.acknowledged(1, 0.080, 2.0);
        assert_eq!(window.limit(), before / 2);
        window.acknowledged(1, 0.080, 2.01);
        assert_eq!(window.limit(), before / 2);
        window.acknowledged(1, 0.080, 2.2);
        assert_eq!(window.limit(), before / 4);
        window.acknowledged(256 << 10, 0.020, 3.0);
        assert_eq!(window.limit(), before / 4 + TransferWindow::CHUNK_SIZE);
        assert_eq!(TransferWindow::new(1).limit(), TransferWindow::MINIMUM_LIMIT);
        assert_eq!(TransferWindow::new(usize::MAX).limit(), TransferWindow::MAXIMUM_LIMIT);
    }

    fn make_tree(root: &Path) -> PathBuf {
        let folder = root.join("資料");
        fs::create_dir_all(folder.join("sub")).unwrap();
        fs::write(folder.join("メモ.txt"), "こんにちは").unwrap();
        fs::write(folder.join("sub/big.bin"), (0..300_000u32).map(|i| (i % 251) as u8).collect::<Vec<_>>()).unwrap();
        fs::write(folder.join("empty"), "").unwrap();
        fs::write(folder.join("run.sh"), "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(folder.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
            std::os::unix::fs::symlink("big.bin", folder.join("sub/inside")).unwrap();
            std::os::unix::fs::symlink("../../../etc/passwd", folder.join("outside")).unwrap();
        }
        folder
    }

    #[test]
    fn files_survive_a_sender_to_receiver_run() {
        let scratch = Scratch::new("run");
        let source = make_tree(&scratch.0);
        let manifest = Manifest::build(std::slice::from_ref(&source)).unwrap();
        let paths: Vec<_> = manifest.items.iter().map(|item| item.relative_path.as_str()).collect();
        assert_eq!(paths[0], "資料");
        assert!(!paths.contains(&"資料/outside"));
        assert_eq!(manifest.sources.len(), 3);
        let offer = FileOffer {
            transfer_id: 5,
            items: manifest.items.clone(),
            total_bytes: manifest.total_bytes,
            purpose: dm_protocol::FilePurpose::Save {},
        };
        let staging = scratch.0.join("incoming");
        fs::create_dir_all(&staging).unwrap();
        let mut receiver = Receiver::new(offer, &staging, Rules::for_this_machine()).unwrap();
        let mut sender = Sender::new(5, manifest);
        let mut now = 0.0;
        let mut acknowledgements = 0;
        while !receiver.is_complete() {
            let mut sent = Vec::new();
            while sender.can_send() {
                sent.push(sender.next_packet(now).unwrap());
            }
            assert!(!sent.is_empty(), "the sender stalled");
            for packet in sent {
                if receiver.receive(&packet).unwrap() {
                    acknowledgements += 1;
                    now += 0.01;
                    sender.acknowledge(receiver.received_bytes(), now);
                }
            }
        }
        assert!(acknowledgements >= 2);
        assert_eq!(receiver.finish(), vec![staging.join("資料")]);
        let copy = staging.join("資料");
        for relative in ["メモ.txt", "sub/big.bin", "run.sh"] {
            assert_eq!(fs::read(copy.join(relative)).unwrap(), fs::read(source.join(relative)).unwrap(), "{relative}");
        }
        assert_eq!(fs::metadata(copy.join("empty")).unwrap().len(), 0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(copy.join("run.sh")).unwrap().permissions().mode() & 0o111, 0o111);
            assert_eq!(fs::read_link(copy.join("sub/inside")).unwrap(), Path::new("big.bin"));
            assert!(!copy.join("outside").exists());
        }
    }

    #[test]
    fn sender_stops_at_its_window() {
        let scratch = Scratch::new("window");
        let path = scratch.0.join("big.bin");
        fs::write(&path, vec![0u8; 3 << 20]).unwrap();
        let mut sender = Sender::new(1, Manifest::build(&[path]).unwrap());
        let mut sent = 0;
        while sender.can_send() {
            sent += sender.next_packet(0.0).unwrap().data.len();
        }
        assert_eq!(sent, TransferWindow::INITIAL_LIMIT);
        sender.acknowledge(sent as u64, 0.02);
        assert!(sender.can_send());
    }

    #[test]
    fn receiver_refuses_packets_out_of_order() {
        let scratch = Scratch::new("order");
        let mut receiver =
            Receiver::new(offer(vec![file("a", 10), file("b", 10)]), &scratch.0, Rules::for_this_machine()).unwrap();
        let packet = |transfer_id, item_index, offset, len| FilePacket { transfer_id, item_index, offset, data: vec![0; len] };
        assert_eq!(receiver.receive(&packet(1, 1, 0, 5)), Err(Failure::UnexpectedPacket));
        assert_eq!(receiver.receive(&packet(1, 0, 3, 5)), Err(Failure::UnexpectedPacket));
        assert_eq!(receiver.receive(&packet(2, 0, 0, 5)), Err(Failure::UnexpectedPacket));
        assert_eq!(receiver.receive(&packet(1, 0, 0, 11)), Err(Failure::UnexpectedPacket));
        assert_eq!(receiver.receive(&packet(1, 0, 0, 0)), Err(Failure::UnexpectedPacket));
        assert_eq!(receiver.receive(&packet(1, 0, 0, 5)), Ok(false));
        assert_eq!(receiver.received_bytes(), 5);
    }

    #[test]
    fn receiver_writes_nothing_for_an_unsafe_offer() {
        let scratch = Scratch::new("unsafe");
        let staging = scratch.0.join("in");
        fs::create_dir_all(&staging).unwrap();
        assert!(Receiver::new(offer(vec![file("../evil", 0)]), &staging, Rules::for_this_machine()).is_err());
        assert!(!scratch.0.join("evil").exists());
        assert_eq!(fs::read_dir(&staging).unwrap().count(), 0);
    }

    #[test]
    fn abort_removes_what_came() {
        let scratch = Scratch::new("abort");
        let staging = scratch.0.join("in");
        fs::create_dir_all(&staging).unwrap();
        let mut receiver = Receiver::new(offer(vec![file("a", 4)]), &staging, Rules::for_this_machine()).unwrap();
        receiver.receive(&FilePacket { transfer_id: 1, item_index: 0, offset: 0, data: vec![1, 2] }).unwrap();
        receiver.abort();
        assert!(!staging.exists());
    }

    #[test]
    fn moving_keeps_existing_files() {
        let scratch = Scratch::new("move");
        let folder = scratch.0.join("Downloads");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("a.txt"), "old").unwrap();
        let incoming = scratch.0.join("a.txt");
        fs::write(&incoming, "new").unwrap();
        let tree = make_tree(&scratch.0);
        let moved = move_into(&[incoming, tree.clone()], &folder).unwrap();
        assert_eq!(moved, vec![folder.join("a 2.txt"), folder.join("資料")]);
        assert_eq!(fs::read_to_string(folder.join("a.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(&moved[0]).unwrap(), "new");
        assert!(folder.join("資料/sub/big.bin").exists());
        assert!(!tree.exists());
    }

    #[test]
    fn same_named_top_level_items_get_distinct_names() {
        let scratch = Scratch::new("names");
        let (first, second) = (scratch.0.join("a"), scratch.0.join("b"));
        for folder in [&first, &second] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("report.txt"), "x").unwrap();
        }
        let manifest = Manifest::build(&[first.join("report.txt"), second.join("report.txt")]).unwrap();
        let names: Vec<_> = manifest.items.iter().map(|item| item.relative_path.as_str()).collect();
        assert_eq!(names, ["report.txt", "report 2.txt"]);
        assert_eq!(Manifest::build(&[]), Err(Failure::NothingToSend));
    }

    #[test]
    fn concurrent_move_into_never_overwrites() {
        let scratch = Scratch::new("concurrent-move");
        let folder = scratch.0.join("Downloads");
        fs::create_dir_all(&folder).unwrap();
        let workers = 8usize;
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(workers));
        let mut sources = Vec::new();
        for idx in 0..workers {
            let dir = scratch.0.join(format!("src-{idx}"));
            fs::create_dir_all(&dir).unwrap();
            let file_path = dir.join("clip.mp4");
            fs::write(&file_path, format!("payload-{idx}")).unwrap();
            let nested = dir.join("bundle");
            fs::create_dir_all(&nested).unwrap();
            fs::write(nested.join("inner.txt"), format!("dir-{idx}")).unwrap();
            sources.push((idx, file_path, nested));
        }
        let handles: Vec<_> = sources
            .into_iter()
            .map(|(idx, file_path, nested)| {
                let folder = folder.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    let moved = move_into(&[file_path, nested], &folder).unwrap();
                    (idx, moved)
                })
            })
            .collect();
        let mut file_names = HashSet::new();
        let mut dir_names = HashSet::new();
        for handle in handles {
            let (idx, moved) = handle.join().unwrap();
            assert_eq!(fs::read_to_string(&moved[0]).unwrap(), format!("payload-{idx}"));
            assert_eq!(fs::read_to_string(moved[1].join("inner.txt")).unwrap(), format!("dir-{idx}"));
            assert!(file_names.insert(moved[0].clone()));
            assert!(dir_names.insert(moved[1].clone()));
        }
        assert_eq!(file_names.len(), workers);
        assert_eq!(dir_names.len(), workers);
    }
}
