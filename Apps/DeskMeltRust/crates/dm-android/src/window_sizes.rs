//! The size of each window being viewed, and what this device asked of it (A-10): in fit mode the stage asks the server
//! for its own size and gives the window's own size back when it leaves; in keep mode the window stays as it is.
//! Displays (the entire screen) and dialogs are never resized.

use std::collections::HashMap;
use std::time::Instant;

use dm_client_core::size_ledger::RemoteSizeLedger;
use dm_protocol::{Rect, Size};

use crate::session::WindowSize;

struct Tracked {
    /// The size the server last reported, in points.
    size: Size,
    ledger: RemoteSizeLedger,
    /// A window of an app: a display or a dialog is shown as it is.
    can_resize: bool,
    keeps_size: bool,
    /// A Windows window's close button in the video, from its stream's start and changes: the window list does not carry
    /// it (review R3, 2026-11-30).
    close_bounds: Option<Rect>,
}

impl Tracked {
    fn is_fit(&self) -> bool {
        self.can_resize && !self.keeps_size
    }
}

#[derive(Default)]
pub struct WindowSizes {
    windows: HashMap<u32, Tracked>,
}

impl WindowSizes {
    pub fn opened(&mut self, window_id: u32, size: Size, can_resize: bool, keeps_size: bool) {
        self.windows.insert(window_id, Tracked { size, ledger: RemoteSizeLedger::new(size), can_resize, keeps_size, close_bounds: None });
    }

    /// The window's close button as its stream's start, a change or a new stream after a reconnect reported it.
    pub fn set_close_bounds(&mut self, window_id: u32, bounds: Option<Rect>) {
        if let Some(window) = self.windows.get_mut(&window_id) {
            window.close_bounds = bounds;
        }
    }

    /// The close buttons of the windows being viewed, with the size they belong to.
    pub fn close_buttons(&self) -> HashMap<u32, (Rect, Size)> {
        self.windows.iter().filter_map(|(&id, window)| window.close_bounds.map(|bounds| (id, (bounds, window.size)))).collect()
    }

    /// The server reported the window's size (also with every title change, at the same size).
    pub fn changed(&mut self, window_id: u32, size: Size, now: Instant) {
        if let Some(window) = self.windows.get_mut(&window_id) {
            window.size = size;
            window.ledger.remote_changed(size, now);
        }
    }

    /// The window got a new stream (after a reconnect).
    pub fn reconnected(&mut self, window_id: u32, size: Size, now: Instant) {
        if let Some(window) = self.windows.get_mut(&window_id) {
            window.ledger.reconnected();
            window.size = size;
            window.ledger.remote_changed(size, now);
        }
    }

    /// The size to ask for so that the window fills a stage of `stage` points: none in keep mode, for a display or a
    /// dialog, or when the window is there or on its way.
    pub fn fit(&mut self, window_id: u32, stage: Size, now: Instant) -> Option<Size> {
        let window = self.windows.get_mut(&window_id)?;
        if !window.is_fit() {
            return None;
        }
        window.ledger.request(stage, now)
    }

    /// Fit or keep: becoming keep gives the window its own size back (what to ask for, if anything).
    pub fn set_keeps_size(&mut self, window_id: u32, keeps_size: bool, now: Instant) -> Option<Size> {
        let window = self.windows.get_mut(&window_id)?;
        window.keeps_size = keeps_size;
        if keeps_size { window.ledger.restore(now) } else { None }
    }

    /// The window is no longer shown here: what to ask for to give it its own size back.
    pub fn restore(&mut self, window_id: u32, now: Instant) -> Option<Size> {
        self.windows.get_mut(&window_id)?.ledger.restore(now)
    }

    pub fn remove(&mut self, window_id: u32) {
        self.windows.remove(&window_id);
    }

    pub fn snapshot(&self) -> Vec<WindowSize> {
        self.windows
            .iter()
            .map(|(&window_id, window)| WindowSize {
                window_id,
                width: window.size.width,
                height: window.size.height,
                is_fit: window.is_fit(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: f64, height: f64) -> Size {
        Size::new(width, height)
    }

    #[test]
    fn fit_asks_once_and_leaving_gives_the_size_back() {
        let now = Instant::now();
        let mut sizes = WindowSizes::default();
        sizes.opened(7, size(1000.0, 700.0), true, false);
        assert_eq!(sizes.fit(7, size(600.0, 400.0), now), Some(size(600.0, 400.0)));
        assert_eq!(sizes.fit(7, size(600.0, 400.0), now), None);
        sizes.changed(7, size(600.0, 400.0), now);
        assert_eq!(sizes.restore(7, now), Some(size(1000.0, 700.0)));
    }

    #[test]
    fn keep_mode_and_displays_are_never_resized() {
        let now = Instant::now();
        let mut sizes = WindowSizes::default();
        sizes.opened(1, size(1000.0, 700.0), true, true);
        sizes.opened(2, size(1280.0, 800.0), false, false);
        assert_eq!(sizes.fit(1, size(600.0, 400.0), now), None);
        assert_eq!(sizes.fit(2, size(600.0, 400.0), now), None);
        assert_eq!(sizes.restore(1, now), None);
        assert!(sizes.snapshot().iter().all(|window| !window.is_fit));
    }

    #[test]
    fn switching_to_keep_gives_the_size_back() {
        let now = Instant::now();
        let mut sizes = WindowSizes::default();
        sizes.opened(7, size(1000.0, 700.0), true, false);
        sizes.fit(7, size(600.0, 400.0), now);
        sizes.changed(7, size(600.0, 400.0), now);
        assert_eq!(sizes.set_keeps_size(7, true, now), Some(size(1000.0, 700.0)));
        assert_eq!(sizes.fit(7, size(600.0, 400.0), now), None);
        assert_eq!(sizes.set_keeps_size(7, false, now), None);
    }

    #[test]
    fn the_close_button_of_a_viewed_window_is_kept_until_it_changes() {
        let mut sizes = WindowSizes::default();
        sizes.opened(7, size(800.0, 600.0), true, false);
        let bounds = Rect::new(754.0, 0.0, 46.0, 30.0);
        sizes.set_close_bounds(7, Some(bounds));
        assert_eq!(sizes.close_buttons().get(&7), Some(&(bounds, size(800.0, 600.0))));
        sizes.set_close_bounds(7, None);
        assert!(sizes.close_buttons().is_empty());
        sizes.set_close_bounds(8, Some(bounds));
        assert!(sizes.close_buttons().is_empty(), "a window that is not viewed has none");
    }

    #[test]
    fn an_unknown_window_does_nothing() {
        let now = Instant::now();
        let mut sizes = WindowSizes::default();
        assert_eq!(sizes.fit(9, size(1.0, 1.0), now), None);
        assert_eq!(sizes.restore(9, now), None);
        sizes.changed(9, size(1.0, 1.0), now);
        assert!(sizes.snapshot().is_empty());
    }
}
