//! When a file was last changed, as the app list reports it (`LaunchableApp.modified_at`): seconds since 1970.

use std::path::Path;
use std::time::UNIX_EPOCH;

/// The modification time of `path` in seconds since 1970; None when it cannot be read (or predates 1970).
pub fn modified_at(path: &Path) -> Option<i64> {
    let elapsed = std::fs::metadata(path).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(elapsed.as_secs()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn reports_the_modification_time_in_seconds() {
        let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("deskmelt-file-date-{}-{unique}", std::process::id()));
        std::fs::write(&path, b"x").unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000)).unwrap();
        drop(file);
        assert_eq!(modified_at(&path), Some(1_700_000_000));
        let later = SystemTime::now();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
        assert_ne!(modified_at(&path), Some(1_700_000_000), "a changed file has another date");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_file_has_no_date() {
        assert_eq!(modified_at(Path::new("/definitely/not/here/deskmelt")), None);
    }
}
