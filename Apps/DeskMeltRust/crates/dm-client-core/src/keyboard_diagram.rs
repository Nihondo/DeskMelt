//! The picture of a keyboard that the settings draw (graphical settings, 2026-11-29): the alphabet block (four rows) of an ANSI,
//! ISO or JIS keyboard as rectangles in key units, `UNITS_WIDE` wide. The table is `DMInput/KeyboardDiagram.swift`'s, read from
//! `Packages/DeskMeltKit/Tests/Fixtures/keyboard-diagram/layouts.json` (the Swift test writes it; there is no second copy here).
//! Android reads it through `dm-android` and the Windows client draws it with GDI, so every client shows the same picture.
//!
//! Only what tells the layouts apart is exact (the shape of Return, the keys beside the Shift keys, 英数 / かな around the
//! space bar); the number row and the function row are left out.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

/// How wide every row is, in key units.
pub const UNITS_WIDE: f64 = 15.0;
/// The rows drawn.
pub const ROW_COUNT: usize = 4;

// parity: P-keyboard-diagram
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    Ansi,
    Iso,
    Jis,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Layout::Ansi, Layout::Iso, Layout::Jis];

    /// The name the fixture uses.
    pub fn name(self) -> &'static str {
        match self {
            Layout::Ansi => "ansi",
            Layout::Iso => "iso",
            Layout::Jis => "jis",
        }
    }
}

/// What a key is, so that the pictures can pick keys out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyId {
    Letter,
    ShiftLeft,
    ShiftRight,
    Enter,
    IsoSection,
    HashKey,
    Ro,
    Slash,
    Space,
    Eisu,
    Kana,
    Modifier,
    Other,
}

impl KeyId {
    const ALL: [KeyId; 13] = [
        KeyId::Letter, KeyId::ShiftLeft, KeyId::ShiftRight, KeyId::Enter, KeyId::IsoSection, KeyId::HashKey, KeyId::Ro,
        KeyId::Slash, KeyId::Space, KeyId::Eisu, KeyId::Kana, KeyId::Modifier, KeyId::Other,
    ];

    /// The name the fixture uses (the Swift `KeyboardDiagram.ID` raw value).
    pub fn name(self) -> &'static str {
        match self {
            KeyId::Letter => "letter",
            KeyId::ShiftLeft => "shiftLeft",
            KeyId::ShiftRight => "shiftRight",
            KeyId::Enter => "enter",
            KeyId::IsoSection => "isoSection",
            KeyId::HashKey => "hashKey",
            KeyId::Ro => "ro",
            KeyId::Slash => "slash",
            KeyId::Space => "space",
            KeyId::Eisu => "eisu",
            KeyId::Kana => "kana",
            KeyId::Modifier => "modifier",
            KeyId::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    fn overlaps(&self, other: &Rect) -> bool {
        self.x < other.x + other.width - 1e-9
            && other.x < self.x + self.width - 1e-9
            && self.y < other.y + other.height - 1e-9
            && other.y < self.y + self.height - 1e-9
    }
}

/// One key: one rectangle, or two overlapping ones for the L-shaped Return of ISO and JIS keyboards.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub id: KeyId,
    pub label: String,
    pub rects: Vec<Rect>,
}

const TABLE: &str = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/keyboard-diagram/layouts.json");

struct Diagram {
    keys: Vec<Key>,
    distinguishing: Vec<usize>,
}

fn table() -> &'static HashMap<Layout, Diagram> {
    static TABLE_PARSED: OnceLock<HashMap<Layout, Diagram>> = OnceLock::new();
    TABLE_PARSED.get_or_init(|| {
        let root: Value = serde_json::from_str(TABLE).expect("layouts.json");
        Layout::ALL
            .into_iter()
            .map(|layout| {
                let entry = &root["layouts"][layout.name()];
                let keys = entry["keys"].as_array().expect("keys").iter().map(|key| {
                    let name = key["id"].as_str().unwrap_or("other");
                    let rects = key["rects"].as_array().expect("rects").iter().map(|rect| {
                        let v: Vec<f64> = rect.as_array().expect("rect").iter().map(|n| n.as_f64().unwrap_or(0.0)).collect();
                        Rect { x: v[0], y: v[1], width: v[2], height: v[3] }
                    });
                    Key {
                        id: KeyId::ALL.into_iter().find(|id| id.name() == name).unwrap_or(KeyId::Other),
                        label: key["label"].as_str().unwrap_or("").to_string(),
                        rects: rects.collect(),
                    }
                });
                let distinguishing = entry["distinguishing"].as_array().expect("distinguishing").iter()
                    .filter_map(|index| index.as_u64().map(|index| index as usize));
                (layout, Diagram { keys: keys.collect(), distinguishing: distinguishing.collect() })
            })
            .collect()
    })
}

/// The keys of a layout, in drawing order.
pub fn keys(layout: Layout) -> Vec<Key> {
    table()[&layout].keys.clone()
}

/// The keys that set the layout apart from the other two: drawn in the accent colour (indexes into `keys(layout)`).
pub fn distinguishing(layout: Layout) -> Vec<usize> {
    table()[&layout].distinguishing.clone()
}

/// `true` when no two keys overlap (the parts of one key may).
pub fn has_no_overlapping_keys(keys: &[Key]) -> bool {
    for (index, key) in keys.iter().enumerate() {
        for other in &keys[index + 1..] {
            if key.rects.iter().any(|rect| other.rects.iter().any(|candidate| rect.overlaps(candidate))) {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/keyboard-diagram/layouts.json");
        serde_json::from_str(text).expect("layouts.json")
    }

    #[test]
    fn the_table_is_the_one_swift_draws() {
        let fixture = fixture();
        assert_eq!(fixture["unitsWide"].as_f64(), Some(UNITS_WIDE));
        assert_eq!(fixture["rowCount"].as_u64(), Some(ROW_COUNT as u64));
        for layout in Layout::ALL {
            let expected = &fixture["layouts"][layout.name()];
            let actual = keys(layout);
            assert_eq!(actual.len(), expected["keys"].as_array().unwrap().len(), "{layout:?}: number of keys");
            // Every id in the file is one this build knows (an unknown one would be drawn as `other`).
            for (key, entry) in actual.iter().zip(expected["keys"].as_array().unwrap()) {
                assert_eq!(key.id.name(), entry["id"].as_str().unwrap(), "{layout:?}");
            }
            assert!(!distinguishing(layout).is_empty(), "{layout:?}");
        }
    }

    #[test]
    fn keys_do_not_overlap_and_every_row_is_as_wide_as_the_others() {
        for layout in Layout::ALL {
            let keys = keys(layout);
            assert!(has_no_overlapping_keys(&keys), "{layout:?}");
            for row in 0..ROW_COUNT {
                // At a quarter of the row's height: the lower part of the L-shaped Return starts half a row down.
                let probe = row as f64 + 0.25;
                let covered: f64 = keys
                    .iter()
                    .flat_map(|key| &key.rects)
                    .filter(|rect| rect.y <= probe && rect.y + rect.height > probe)
                    .map(|rect| rect.width)
                    .sum();
                assert!((covered - UNITS_WIDE).abs() < 1e-9, "{layout:?} row {row}: {covered}");
            }
        }
    }

    #[test]
    fn each_layout_has_the_keys_that_tell_it_apart() {
        let has = |layout, id| keys(layout).iter().any(|key| key.id == id);
        assert!(has(Layout::Iso, KeyId::IsoSection) && !has(Layout::Ansi, KeyId::IsoSection) && !has(Layout::Jis, KeyId::IsoSection));
        assert!(has(Layout::Jis, KeyId::Ro) && has(Layout::Jis, KeyId::Eisu) && has(Layout::Jis, KeyId::Kana));
        assert!(!has(Layout::Ansi, KeyId::Ro) && !has(Layout::Iso, KeyId::Kana));
        for layout in Layout::ALL {
            let count = distinguishing(layout).len();
            assert!((1..=4).contains(&count), "{layout:?}");
        }
    }
}
