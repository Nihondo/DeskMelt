//! The server's desktop widgets for the Kotlin side (A-66, G-102): what the stage's overlay and the server screen's picker
//! show, the overlay's layout (P-widget-overlay-layout) and the chosen keys kept per server in `files/widgets.json`
//! (`dm_client_core::widget_selection::Store`, the same document as the Windows client's).

use std::path::{Path, PathBuf};

use dm_client_core::connection::HostConnection;
use dm_client_core::widget_overlay_layout;
use dm_client_core::widget_selection::{self, Store};
use dm_protocol::{Size, WidgetInfo};

/// One widget of the server.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WidgetSummary {
    pub window_id: u32,
    pub key: String,
    pub title: String,
    pub app_name: String,
    /// Points.
    pub width: f64,
    pub height: f64,
    /// Grows with every new picture; 0 before the first.
    pub revision: u64,
}

/// What the overlay and the picker show.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct WidgetSnapshot {
    /// The server's list has come on this connection.
    pub is_listed: bool,
    /// Every widget of the server, in its order.
    pub all: Vec<WidgetSummary>,
    /// The chosen ones the server has now, in the chosen order.
    pub chosen: Vec<WidgetSummary>,
    /// Every chosen key, including those the server does not have now.
    pub chosen_keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WidgetFrame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WidgetLayout {
    /// One per size given, in their order.
    pub frames: Vec<WidgetFrame>,
    pub scale: f64,
    /// The height of the content: the available one, or more when it scrolls.
    pub content_height: f64,
    pub corner_radius: f64,
}

fn summary(widget: &WidgetInfo, connection: &HostConnection) -> WidgetSummary {
    WidgetSummary {
        window_id: widget.window_id,
        key: widget.key.clone(),
        title: widget.title.clone(),
        app_name: widget.app_name.clone(),
        width: widget.size.width,
        height: widget.size.height,
        revision: connection.widget_picture(widget.window_id).map_or(0, |(_, revision)| revision),
    }
}

pub(crate) fn snapshot(connection: &HostConnection) -> WidgetSnapshot {
    let all = connection.widget_list().map(|list| list.widgets.iter().map(|widget| summary(widget, connection)).collect());
    WidgetSnapshot {
        is_listed: all.is_some(),
        all: all.unwrap_or_default(),
        chosen: connection.chosen_widgets().into_iter().map(|widget| summary(widget, connection)).collect(),
        chosen_keys: connection.widget_keys().to_vec(),
    }
}

pub(crate) fn store_path(directory: &str) -> PathBuf {
    PathBuf::from(directory).join("widgets.json")
}

/// One reader or writer of `widgets.json` at a time in this process: every connection's choices and forgetting a server
/// read the whole file and write it back (review c31532d..09b174a, agy R15).
static STORE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn load(path: &Path) -> Store {
    let _lock = STORE_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    read(path)
}

fn read(path: &Path) -> Store {
    std::fs::read_to_string(path).map(|json| Store::from_json(&json)).unwrap_or_default()
}

/// Written beside it and moved over it, so that a reader never sees half a file.
fn save(path: &Path, store: &Store) {
    let temporary = path.with_extension("json.tmp");
    let written = std::fs::write(&temporary, store.to_json()).and_then(|()| std::fs::rename(&temporary, path));
    if let Err(error) = written {
        log::warn!("widgets.json not written: {error}");
    }
}

/// Keeps `keys` for the server `server_id` (`host:port`) and gives back what was kept.
pub(crate) fn remember(directory: &str, server_id: &str, keys: &[String]) -> Vec<String> {
    let path = store_path(directory);
    let _lock = STORE_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut store = read(&path);
    store.set(server_id, keys);
    save(&path, &store);
    store.keys(server_id)
}

/// The chosen `keys` with `key` moved `offset` places among the chosen widgets the server has now (`chosen`, in the
/// chosen order); the keys of widgets not on the server now stay at the end, as the picker lists them.
pub(crate) fn moved_among_chosen(keys: &[String], chosen: &[String], key: &str, offset: isize) -> Vec<String> {
    let Some(index) = chosen.iter().position(|k| k == key) else { return keys.to_vec() };
    let mut result = widget_selection::moved(chosen, index, offset);
    result.extend(keys.iter().filter(|k| !chosen.contains(k)).cloned());
    result
}

/// "Forget Them": the chosen `keys` the server has now (`present`, in the chosen order). Without a list (`None`: a lost
/// connection forgot it before the tap was handled) nothing is known to be missing, and every key stays (review
/// 09b174a..aab214b, Codex R2).
pub(crate) fn without_missing(keys: &[String], present: Option<Vec<String>>) -> Vec<String> {
    present.unwrap_or_else(|| keys.to_vec())
}

/// The server was forgotten: its chosen widgets go too.
#[uniffi::export]
pub fn forget_widget_selection(directory: String, server_id: String) {
    let path = store_path(&directory);
    let _lock = STORE_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut store = read(&path);
    if store.forget(&server_id) {
        save(&path, &store);
    }
}

/// Where the overlay's tiles go in a space of `width` × `height` (P-widget-overlay-layout).
#[uniffi::export]
pub fn widget_overlay_layout(sizes: Vec<WidgetFrame>, width: f64, height: f64) -> WidgetLayout {
    let sizes: Vec<Size> = sizes.iter().map(|size| Size { width: size.width, height: size.height }).collect();
    let layout = widget_overlay_layout::make(&sizes, Size { width, height });
    WidgetLayout {
        frames: layout
            .frames
            .iter()
            .map(|frame| WidgetFrame { x: frame.origin.x, y: frame.origin.y, width: frame.size.width, height: frame.size.height })
            .collect(),
        scale: layout.scale,
        content_height: layout.content_size.height,
        corner_radius: layout.corner_radius,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_kept_per_server_and_forgotten_with_it() {
        let directory = std::env::temp_dir().join(format!("dm-android-widgets-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let directory = directory.to_string_lossy().to_string();
        assert_eq!(remember(&directory, "mac:47800", &["b".into(), "a".into()]), vec!["b".to_string(), "a".to_string()]);
        remember(&directory, "pc:47800", &["c".into()]);
        forget_widget_selection(directory.clone(), "mac:47800".into());
        let store = load(&store_path(&directory));
        assert!(store.keys("mac:47800").is_empty());
        assert_eq!(store.keys("pc:47800"), vec!["c".to_string()]);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_chosen_widget_moves_among_those_the_server_has_and_the_missing_ones_stay_last() {
        let keys: Vec<String> = ["gone", "a", "b", "c"].map(String::from).to_vec();
        let chosen: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        assert_eq!(moved_among_chosen(&keys, &chosen, "c", -1), ["a", "c", "b", "gone"].map(String::from));
        assert_eq!(moved_among_chosen(&keys, &chosen, "a", -1), ["a", "b", "c", "gone"].map(String::from));
        assert_eq!(moved_among_chosen(&keys, &chosen, "gone", 1), keys);
    }

    #[test]
    fn forgetting_the_missing_widgets_without_a_list_keeps_every_key() {
        let keys: Vec<String> = ["gone", "a"].map(String::from).to_vec();
        assert_eq!(without_missing(&keys, Some(vec!["a".to_string()])), ["a"].map(String::from));
        assert_eq!(without_missing(&keys, None), keys);
    }

    #[test]
    fn the_layout_is_the_shared_one() {
        let layout = widget_overlay_layout(vec![WidgetFrame { x: 0.0, y: 0.0, width: 164.0, height: 164.0 }], 1180.0, 820.0);
        assert_eq!(layout.frames, vec![WidgetFrame { x: 508.0, y: 328.0, width: 164.0, height: 164.0 }]);
        assert_eq!(layout.scale, 1.0);
        assert_eq!(layout.content_height, 820.0);
    }
}
