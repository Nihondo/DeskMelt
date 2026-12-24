//! Cross-platform pure policy helpers for UI element tree queries, role normalization, value capping, and snapshot
//! cache validation (used by the Windows server's UI Automation reader, `deskmelt-server-win/src/win/elements.rs`).
//! The limits and the value cap are the Mac server's too (`ElementTreeReader`, P-element-limits).

use std::collections::HashMap;

pub const DEFAULT_MAX_NODES: usize = 500;
pub const MAX_ALLOWED_NODES: usize = 2000;
pub const MAX_VALUE_CHARS: usize = 512;

/// Maps a Windows UI Automation `CONTROLTYPE_ID` (`50000..=50040`) to DeskMelt's cross-platform normalized role name.
pub fn normalize_control_type(control_type: i32, is_dialog: bool) -> &'static str {
    if is_dialog && (control_type == 50032 || control_type == 50033) {
        return "dialog";
    }
    match control_type {
        50000 | 50031 | 50035 => "button", // Button, SplitButton, HeaderItem
        50002 => "checkBox",               // CheckBox
        50003 => "comboBox",               // ComboBox
        50004 => "textField",              // Edit
        50005 => "link",                   // Hyperlink
        50006 => "image",                  // Image
        50007 | 50029 => "listItem",       // ListItem, DataItem
        50008 => "list",                   // List
        50009 | 50010 => "menu",           // Menu, MenuBar
        50011 => "menuItem",               // MenuItem
        50013 => "radioButton",            // RadioButton
        50014 => "scrollArea",             // ScrollBar
        50015 => "slider",                 // Slider
        50017 | 50021 | 50037 | 50040 => "toolbar", // StatusBar, ToolBar, TitleBar, AppBar
        50018 => "tabGroup",               // Tab
        50019 => "tab",                    // TabItem
        50020 => "staticText",             // Text
        50023 => "tree",                   // Tree
        50024 => "treeItem",               // TreeItem
        50022 | 50025 | 50026 | 50033 | 50034 | 50039 => "group", // ToolTip, Custom, Group, Pane, Header, SemanticZoom
        50028 | 50036 => "table",          // DataGrid, Table
        50030 => "textArea",               // Document
        50032 => "window",                 // Window
        _ => "unknown",
    }
}

/// Truncates string values to at most `MAX_VALUE_CHARS` Unicode scalar values.
// parity: P-element-limits
pub fn truncate_value(value: &str) -> String {
    match value.char_indices().nth(MAX_VALUE_CHARS) {
        Some((end, _)) => value[..end].to_string(),
        None => value.to_string(),
    }
}

/// Effective query limit clamped to `1..=MAX_ALLOWED_NODES` (defaulting to `DEFAULT_MAX_NODES`).
// parity: P-element-limits
pub fn effective_max_nodes(requested: Option<u32>) -> usize {
    requested.map_or(DEFAULT_MAX_NODES, |n| (n as usize).clamp(1, MAX_ALLOWED_NODES))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheError {
    StaleGeneration,
    UnknownElementID,
}

impl CacheError {
    pub fn message(self) -> &'static str {
        match self {
            Self::StaleGeneration => "Stale element generation; capture a fresh snapshot",
            Self::UnknownElementID => "Element ID does not exist in this snapshot",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotWindowKey {
    pub is_display: bool,
    pub handle: usize,
    pub frame: (i32, i32, i32, i32),
}

struct CachedEntry<T> {
    generation: u64,
    key: SnapshotWindowKey,
    elements: HashMap<u32, T>,
}

/// Per-stream generation-checked element cache owned by the server input thread.
pub struct SnapshotCache<T> {
    next_generation: u64,
    entries: HashMap<u32, CachedEntry<T>>,
}

impl<T> Default for SnapshotCache<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> SnapshotCache<T> {
    pub fn new() -> Self {
        Self { next_generation: 1, entries: HashMap::new() }
    }

    pub fn store(&mut self, stream_id: u32, key: SnapshotWindowKey, elements: HashMap<u32, T>) -> u64 {
        let generation = self.next_generation;
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        self.entries.insert(stream_id, CachedEntry { generation, key, elements });
        generation
    }

    pub fn lookup(
        &mut self,
        stream_id: u32,
        generation: u64,
        element_id: u32,
        current_key: SnapshotWindowKey,
    ) -> Result<&T, CacheError> {
        let Some(entry) = self.entries.get(&stream_id) else {
            return Err(CacheError::StaleGeneration);
        };
        if entry.generation != generation {
            return Err(CacheError::StaleGeneration);
        }
        if !entry.key.is_display
            && (current_key.is_display || entry.key.handle != current_key.handle || entry.key.frame != current_key.frame)
        {
            self.entries.remove(&stream_id);
            return Err(CacheError::StaleGeneration);
        }
        let Some(entry) = self.entries.get(&stream_id) else {
            return Err(CacheError::StaleGeneration);
        };
        entry.elements.get(&element_id).ok_or(CacheError::UnknownElementID)
    }

    pub fn invalidate(&mut self, stream_id: u32) {
        self.entries.remove(&stream_id);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `Tests/Fixtures/server/element-limits.json`, run by the Mac server's `ElementTreeReaderTests` too.
    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/element-limits.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        for case in fixture["maxNodes"].as_array().unwrap() {
            let requested = case["requested"].as_u64().map(|n| u32::try_from(n).unwrap());
            assert_eq!(effective_max_nodes(requested) as u64, case["expected"].as_u64().unwrap(), "{case}");
        }
        for case in fixture["truncate"].as_array().unwrap() {
            let value = case["unit"].as_str().unwrap().repeat(case["times"].as_u64().unwrap() as usize);
            let cut = truncate_value(&value);
            assert_eq!(cut.chars().count() as u64, case["expectedScalars"].as_u64().unwrap(), "{case}");
            assert!(value.starts_with(&cut), "{case}");
        }
    }

    #[test]
    fn normalizes_uia_control_types() {
        assert_eq!(normalize_control_type(50000, false), "button");
        assert_eq!(normalize_control_type(50004, false), "textField");
        assert_eq!(normalize_control_type(50030, false), "textArea");
        assert_eq!(normalize_control_type(50018, false), "tabGroup");
        assert_eq!(normalize_control_type(50019, false), "tab");
        assert_eq!(normalize_control_type(50032, false), "window");
        assert_eq!(normalize_control_type(50032, true), "dialog");
        assert_eq!(normalize_control_type(99999, false), "unknown");
    }

    #[test]
    fn truncates_values_on_char_boundary() {
        let ascii = "x".repeat(MAX_VALUE_CHARS + 20);
        assert_eq!(truncate_value(&ascii).chars().count(), MAX_VALUE_CHARS);
        let multibyte = "あ".repeat(MAX_VALUE_CHARS + 5);
        assert_eq!(truncate_value(&multibyte).chars().count(), MAX_VALUE_CHARS);
    }

    #[test]
    fn clamps_max_nodes_within_bounds() {
        assert_eq!(effective_max_nodes(None), DEFAULT_MAX_NODES);
        assert_eq!(effective_max_nodes(Some(0)), 1);
        assert_eq!(effective_max_nodes(Some(5000)), MAX_ALLOWED_NODES);
    }

    #[test]
    fn cache_invalidates_on_window_move_or_new_generation() {
        let mut cache = SnapshotCache::new();
        let key = SnapshotWindowKey { is_display: false, handle: 42, frame: (0, 0, 800, 600) };
        let gen1 = cache.store(1, key, HashMap::from([(0, "ok")]));
        assert_eq!(cache.lookup(1, gen1, 0, key), Ok(&"ok"));
        assert_eq!(cache.lookup(1, gen1, 9, key), Err(CacheError::UnknownElementID));

        let moved = SnapshotWindowKey { is_display: false, handle: 42, frame: (50, 0, 800, 600) };
        assert_eq!(cache.lookup(1, gen1, 0, moved), Err(CacheError::StaleGeneration));

        let gen2 = cache.store(1, moved, HashMap::from([(0, "moved")]));
        assert_eq!(gen2, gen1 + 1);
        assert_eq!(cache.lookup(1, gen1, 0, moved), Err(CacheError::StaleGeneration));
        assert_eq!(cache.lookup(1, gen2, 0, moved), Ok(&"moved"));
    }
}
