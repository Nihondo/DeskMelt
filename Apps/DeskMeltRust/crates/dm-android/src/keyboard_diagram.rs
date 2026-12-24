//! The keyboard picture of the settings for Kotlin: the table is `dm_client_core::keyboard_diagram` (the one Swift and the Windows
//! client draw too); this hands it to the app as rectangles in key units, and the app draws them with a Compose `Canvas`.

use dm_client_core::keyboard_diagram as diagram;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DiagramLayout {
    Ansi,
    Iso,
    Jis,
}

impl From<DiagramLayout> for diagram::Layout {
    fn from(layout: DiagramLayout) -> Self {
        match layout {
            DiagramLayout::Ansi => diagram::Layout::Ansi,
            DiagramLayout::Iso => diagram::Layout::Iso,
            DiagramLayout::Jis => diagram::Layout::Jis,
        }
    }
}

/// One rectangle of a key, in key units from the top left of the picture.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct DiagramRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A key of the picture: one rectangle, or two overlapping ones for the L-shaped Return.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DiagramKey {
    pub label: String,
    pub rects: Vec<DiagramRect>,
    /// A key that sets this layout apart from the others: drawn in the accent colour.
    pub is_distinguishing: bool,
}

/// How wide the picture is, in key units.
#[uniffi::export]
pub fn keyboard_diagram_units_wide() -> f64 {
    diagram::UNITS_WIDE
}

/// How many rows the picture has.
#[uniffi::export]
pub fn keyboard_diagram_row_count() -> u32 {
    diagram::ROW_COUNT as u32
}

/// The keys of a layout, in drawing order.
#[uniffi::export]
pub fn keyboard_diagram_keys(layout: DiagramLayout) -> Vec<DiagramKey> {
    let layout = layout.into();
    let distinguishing = diagram::distinguishing(layout);
    diagram::keys(layout)
        .into_iter()
        .enumerate()
        .map(|(index, key)| DiagramKey {
            label: key.label,
            rects: key.rects.iter().map(|rect| DiagramRect { x: rect.x, y: rect.y, width: rect.width, height: rect.height }).collect(),
            is_distinguishing: distinguishing.contains(&index),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_come_as_the_table_has_them() {
        let jis = keyboard_diagram_keys(DiagramLayout::Jis);
        assert_eq!(jis.iter().filter(|key| key.is_distinguishing).count(), 4);
        assert!(jis.iter().any(|key| key.label == "ろ" && key.is_distinguishing));
        let enter = jis.iter().find(|key| key.label == "↩").unwrap();
        assert_eq!(enter.rects.len(), 2);
        let ansi_enter = keyboard_diagram_keys(DiagramLayout::Ansi).into_iter().find(|key| key.label == "↩").unwrap();
        assert_eq!(ansi_enter.rects.len(), 1);
        assert_eq!((keyboard_diagram_units_wide(), keyboard_diagram_row_count()), (15.0, 4));
    }
}
