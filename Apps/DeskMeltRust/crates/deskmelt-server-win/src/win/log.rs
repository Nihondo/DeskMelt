//! The server's log: `%LOCALAPPDATA%\DeskMelt\<instance>\server.log` (the app has no console), one line per event with
//! the local time. Writing is `dm_win::log`, shared with the client; reading the end back (`recent`) is the server's.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows::Win32::System::SystemInformation::GetLocalTime;

static PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn open(path: &Path) {
    *PATH.lock().unwrap() = Some(path.to_path_buf());
    dm_win::log::open(path);
}

/// The newest lines of the log that match `query`, for `requestLogs` (protocol 23). Reads only the end of the file.
pub fn recent(query: &dm_protocol::LogQuery) -> Result<dm_core::log_query::Selection, String> {
    use dm_core::log_query::{MAX_TAIL_BYTES, local_seconds, select};
    let path = PATH.lock().unwrap().clone().ok_or("The server has no log file")?;
    let mut file = File::open(&path).map_err(|error| format!("The server log could not be opened: {error}"))?;
    let length = file.metadata().map_err(|error| format!("The server log could not be read: {error}"))?.len();
    let start = length.saturating_sub(MAX_TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).map_err(|error| format!("The server log could not be read: {error}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_TAIL_BYTES).read_to_end(&mut bytes).map_err(|error| format!("The server log could not be read: {error}"))?;
    let text = String::from_utf8_lossy(&bytes);
    // A tail that starts in the middle of a line (or of a character) loses that first piece.
    let text = if start > 0 { text.split_once('\n').map_or("", |(_, rest)| rest) } else { &text };
    let time = unsafe { GetLocalTime() };
    let now = local_seconds(
        i64::from(time.wYear),
        i64::from(time.wMonth),
        i64::from(time.wDay),
        i64::from(time.wHour),
        i64::from(time.wMinute),
        i64::from(time.wSecond),
    );
    Ok(select(text, now, query.since_seconds, query.contains.as_deref(), query.max_lines.map(|n| n as usize)))
}

pub fn line(text: &str) {
    dm_win::log::line(text);
}

/// `format!` into the log.
#[macro_export]
macro_rules! log {
    ($($argument:tt)*) => {
        $crate::win::log::line(&format!($($argument)*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_reads_back_what_was_logged_and_filters_it() {
        let folder = std::env::temp_dir().join(format!("deskmelt-log-test-{}", std::process::id()));
        open(&folder.join("server.log"));
        line("first marker-one");
        line("second marker-two");
        line("third marker-one");
        let all = recent(&dm_protocol::LogQuery { max_lines: None, since_seconds: Some(60.0), contains: Some("MARKER".into()) }).unwrap();
        assert_eq!(all.lines.len(), 3, "{:?}", all.lines);
        assert!(!all.truncated);
        let one = recent(&dm_protocol::LogQuery { max_lines: Some(1), since_seconds: None, contains: Some("marker-one".into()) }).unwrap();
        assert_eq!(one.lines.len(), 1);
        assert!(one.lines[0].ends_with("third marker-one"));
        assert!(one.truncated);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
