//! The pointer picture of each window being viewed (A-37): the server sends its cursor (`WindowCommand::SetCursor`, and with
//! the stream's start) as a PNG, and the app draws it where an attached mouse points, since the system's pointer is hidden
//! over the stage. The same data as the desktop clients' `SetCursor`.

use std::collections::HashMap;

use dm_protocol::CursorImage;

/// A cursor to draw: the PNG (at twice the point size), its size and its hot spot in points from the top-left corner.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CursorSprite {
    pub png: Vec<u8>,
    pub width: f64,
    pub height: f64,
    pub hot_x: f64,
    pub hot_y: f64,
}

#[derive(Default)]
pub(crate) struct CursorBoard {
    by_window: HashMap<u32, CursorImage>,
    /// Counts every change, so that Kotlin knows when to read the picture again.
    revision: u32,
}

impl CursorBoard {
    pub(crate) fn set(&mut self, window_id: u32, image: CursorImage) {
        self.by_window.insert(window_id, image);
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn forget(&mut self, window_id: u32) {
        if self.by_window.remove(&window_id).is_some() {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub(crate) fn revision(&self) -> u32 {
        self.revision
    }

    pub(crate) fn sprite(&self, window_id: u32) -> Option<CursorSprite> {
        let image = self.by_window.get(&window_id)?;
        Some(CursorSprite { png: image.png.clone(), width: image.size.width, height: image.size.height, hot_x: image.hot_spot.x, hot_y: image.hot_spot.y })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_protocol::{Point, Size};

    fn image(width: f64) -> CursorImage {
        CursorImage { png: vec![1, 2], size: Size { width, height: 20.0 }, hot_spot: Point { x: 3.0, y: 4.0 } }
    }

    #[test]
    fn a_window_keeps_its_latest_cursor_and_forgetting_it_changes_the_revision() {
        let mut board = CursorBoard::default();
        assert_eq!(board.sprite(1), None);
        board.set(1, image(10.0));
        board.set(1, image(12.0));
        assert_eq!(board.revision(), 2);
        let sprite = board.sprite(1).unwrap();
        assert_eq!((sprite.width, sprite.height, sprite.hot_x, sprite.hot_y), (12.0, 20.0, 3.0, 4.0));
        board.forget(1);
        assert_eq!((board.sprite(1), board.revision()), (None, 3));
        // Forgetting a window with none is not a change.
        board.forget(2);
        assert_eq!(board.revision(), 3);
    }
}
