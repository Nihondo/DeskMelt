//! The dialogs of the window on the stage (A-35): a window the server opens over another (a save panel, an alert) is a
//! stream of its own whose window has a parent. Each has its own decoder (its own [`VideoSink`], so that the tuned
//! single-stream decoder of the stage is not touched) and its own surface, and the app places it over the parent's
//! picture where it is on the remote machine (the iPad's `dialogFrame`).

use std::collections::HashMap;
use std::sync::Arc;

use dm_client_core::dialog_frame;
use dm_client_core::viewport::Frame as StageFrame;

use crate::stage_geometry::StageRect;
use crate::video::VideoSink;

/// A dialog and where it is, in the remote's points relative to the window it is drawn over: the app scales it with that
/// window's picture. A Mac server's child window with a close button is no dialog: it has a stage of its own
/// (P-child-stage, A-65), so a dialog has no button drawn over it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DialogInfo {
    pub window_id: u32,
    pub parent_window_id: u32,
    pub offset_x: f64,
    pub offset_y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where `dialog` is on the stage, in pixels: where it is on the remote machine relative to its parent (whose width is
/// `parent_width` points), at the scale the parent's picture (`content`) is shown at, kept on the stage of
/// `stage_width` × `stage_height` pixels (scaled down when it does not fit there). The iPad's rule (`P-dialog-frame`).
/// `None` when the parent, the dialog, the picture or the room has no size.
#[uniffi::export]
pub fn dialog_rect(dialog: DialogInfo, parent_width: f64, content: StageRect, stage_width: i32, stage_height: i32) -> Option<StageRect> {
    let shown = StageFrame::new(f64::from(content.left), f64::from(content.top), f64::from(content.width), f64::from(content.height));
    let frame = dialog_frame::place(
        parent_width,
        dialog.offset_x,
        dialog.offset_y,
        dialog.width,
        dialog.height,
        shown,
        f64::from(stage_width),
        f64::from(stage_height),
    )?;
    Some(StageRect {
        left: frame.left.round() as i32,
        top: frame.top.round() as i32,
        width: (frame.width.round() as i32).max(1),
        height: (frame.height.round() as i32).max(1),
    })
}

/// Whether a press of the trackpad's cursor or a mouse at (`x`, `y`) points of a Mac server's window or dialog is on the close
/// button the app draws at (`button_x`, `button_y`) over macOS's sharing indicator (`WindowSummary` / `DialogInfo`): then it
/// follows the Close Button setting instead of clicking the covered button (A-65, the iPad's I-60; P-mac-close-button).
#[uniffi::export]
pub fn is_on_mac_close_button(x: f64, y: f64, button_x: Option<f64>, button_y: Option<f64>) -> bool {
    let origin = button_x.zip(button_y).map(|(x, y)| dm_protocol::Point { x, y });
    dm_client_core::mac_close_button::contains(x, y, origin)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

struct Dialog {
    window_id: u32,
    parent_window_id: u32,
    stream_id: u32,
    sink: Arc<VideoSink>,
}

/// The frames of the windows being viewed (a dialog's place is relative to its parent's) and the dialogs, in the order they
/// opened (the last is in front).
#[derive(Default)]
pub(crate) struct DialogBoard {
    frames: HashMap<u32, Frame>,
    dialogs: Vec<Dialog>,
}

impl DialogBoard {
    /// A window opened (or came back) with this frame: a plain window is only remembered, for its dialogs.
    pub(crate) fn note_frame(&mut self, window_id: u32, frame: Frame) {
        self.frames.insert(window_id, frame);
    }

    /// The dialogs drawn over `from` are drawn over `to` from now on (a window on a stage of its own went, its parent stays).
    pub(crate) fn move_dialogs(&mut self, from: u32, to: u32) {
        self.dialogs.iter_mut().filter(|dialog| dialog.parent_window_id == from).for_each(|dialog| dialog.parent_window_id = to);
    }

    /// A dialog opened (or its stream came back, with a new `stream_id`): it has `sink` for its video.
    pub(crate) fn opened(&mut self, window_id: u32, parent_window_id: u32, stream_id: u32, sink: Arc<VideoSink>) {
        match self.dialogs.iter_mut().find(|dialog| dialog.window_id == window_id) {
            Some(dialog) => {
                dialog.parent_window_id = parent_window_id;
                dialog.stream_id = stream_id;
                dialog.sink = sink;
            }
            None => self.dialogs.push(Dialog { window_id, parent_window_id, stream_id, sink }),
        }
    }

    /// A dialog's stream came back with a new `stream_id`: its video goes to the same sink. Unlike `infos` this does not
    /// need the frames of the dialog and its parent, so a stream that came back before the parent's frame is known (or
    /// after it was forgotten) is still found by its new ID. False when the window is no dialog.
    pub(crate) fn rebound(&mut self, window_id: u32, stream_id: u32) -> bool {
        match self.dialogs.iter_mut().find(|dialog| dialog.window_id == window_id) {
            Some(dialog) => {
                dialog.stream_id = stream_id;
                true
            }
            None => false,
        }
    }

    pub(crate) fn sink_for_stream(&self, stream_id: u32) -> Option<Arc<VideoSink>> {
        self.dialogs.iter().find(|dialog| dialog.stream_id == stream_id).map(|dialog| Arc::clone(&dialog.sink))
    }

    pub(crate) fn sink_for_window(&self, window_id: u32) -> Option<Arc<VideoSink>> {
        self.dialogs.iter().find(|dialog| dialog.window_id == window_id).map(|dialog| Arc::clone(&dialog.sink))
    }

    /// The window a dialog is over; `None` when the window is no dialog.
    pub(crate) fn parent_of(&self, window_id: u32) -> Option<u32> {
        self.dialogs.iter().find(|dialog| dialog.window_id == window_id).map(|dialog| dialog.parent_window_id)
    }

    pub(crate) fn sinks(&self) -> Vec<Arc<VideoSink>> {
        self.dialogs.iter().map(|dialog| Arc::clone(&dialog.sink)).collect()
    }

    /// The window is gone: its frame is forgotten, and when it was a dialog its sink is given back to be stopped. The
    /// dialogs of a window that goes are gone with it (the server ends their streams, which arrive as closes).
    pub(crate) fn forget(&mut self, window_id: u32) -> Option<Arc<VideoSink>> {
        self.frames.remove(&window_id);
        let index = self.dialogs.iter().position(|dialog| dialog.window_id == window_id)?;
        Some(self.dialogs.remove(index).sink)
    }

    /// The dialogs of every window, placed relative to their parents; one whose parent's frame is not known is left out.
    pub(crate) fn infos(&self) -> Vec<DialogInfo> {
        self.dialogs.iter().filter_map(|dialog| self.info(dialog.window_id, dialog.parent_window_id)).collect()
    }

    /// The dialogs with the windows that have a stage of their own (`staged`, each with its parent) among them, and what is
    /// drawn over such a window over its parent ("Headless Mode", A-76). The dialogs are in front.
    pub(crate) fn infos_with_staged(&self, staged: &[(u32, u32)]) -> Vec<DialogInfo> {
        let parent_of = |id: u32| staged.iter().find(|&&(child, _)| child == id).map_or(id, |&(_, parent)| parent);
        staged
            .iter()
            .filter_map(|&(id, parent)| self.info(id, parent))
            .chain(self.dialogs.iter().filter_map(|dialog| self.info(dialog.window_id, parent_of(dialog.parent_window_id))))
            .collect()
    }

    fn info(&self, window_id: u32, parent_window_id: u32) -> Option<DialogInfo> {
        let own = self.frames.get(&window_id)?;
        let parent = self.frames.get(&parent_window_id)?;
        Some(DialogInfo {
            window_id,
            parent_window_id,
            offset_x: own.x - parent.x,
            offset_y: own.y - parent.y,
            width: own.width,
            height: own.height,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    fn sink() -> Arc<VideoSink> {
        VideoSink::new(Arc::new(OnceLock::new()))
    }

    fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
        Frame { x, y, width, height }
    }

    fn dialog(offset_x: f64, offset_y: f64, width: f64, height: f64) -> DialogInfo {
        DialogInfo { window_id: 8, parent_window_id: 7, offset_x, offset_y, width, height }
    }

    #[test]
    fn a_dialog_is_scaled_with_its_parents_picture_and_kept_on_the_stage() {
        // An 800 x 600 pt window shown at half size (400 x 300 px) with a 50 px margin on a 500 x 400 px stage.
        let content = StageRect { left: 50, top: 50, width: 400, height: 300 };
        let rect = |info: DialogInfo| dialog_rect(info, 800.0, content, 500, 400);
        assert_eq!(rect(dialog(200.0, 100.0, 400.0, 200.0)), Some(StageRect { left: 150, top: 100, width: 200, height: 100 }));
        let kept = rect(dialog(700.0, 500.0, 400.0, 200.0)).unwrap();
        assert_eq!((kept.left, kept.top), (300, 300));
        // 2000 x 400 pt would be 1000 px wide at this scale: scaled to the 500 px there is.
        let big = rect(dialog(0.0, 0.0, 2000.0, 400.0)).unwrap();
        assert_eq!((big.width, big.height), (500, 100));
        assert_eq!(rect(dialog(0.0, 0.0, 0.0, 10.0)), None);
        assert_eq!(dialog_rect(dialog(0.0, 0.0, 10.0, 10.0), 0.0, content, 500, 400), None);
    }

    #[test]
    fn a_dialog_is_placed_relative_to_its_parent_and_follows_their_frames() {
        let mut board = DialogBoard::default();
        board.note_frame(1, frame(100.0, 50.0, 800.0, 600.0));
        board.note_frame(2, frame(300.0, 150.0, 400.0, 200.0));
        board.opened(2, 1, 9, sink());
        assert_eq!(board.infos(), [DialogInfo { window_id: 2, parent_window_id: 1, offset_x: 200.0, offset_y: 100.0, width: 400.0, height: 200.0 }]);
        // The parent moves on the remote screen: the dialog's place relative to it follows.
        board.note_frame(1, frame(150.0, 50.0, 800.0, 600.0));
        assert_eq!(board.infos()[0].offset_x, 150.0);
        assert!(board.sink_for_stream(9).is_some() && board.sink_for_stream(10).is_none());
    }

    #[test]
    fn a_press_near_the_drawn_close_button_is_taken_as_it() {
        assert!(is_on_mac_close_button(16.0, 16.0, Some(8.0), Some(8.0)));
        assert!(!is_on_mac_close_button(39.0, 16.0, Some(8.0), Some(8.0)), "the minimize button");
        assert!(!is_on_mac_close_button(16.0, 16.0, None, None), "a window without the button (a Windows server's)");
    }

    #[test]
    fn the_dialogs_over_a_window_that_went_move_to_its_parent() {
        // P (1), its settings window C (2) on a stage of its own, and a menu (3) drawn over C.
        let mut board = DialogBoard::default();
        board.note_frame(1, frame(0.0, 0.0, 800.0, 600.0));
        board.note_frame(2, frame(100.0, 100.0, 300.0, 200.0));
        board.note_frame(3, frame(150.0, 120.0, 100.0, 50.0));
        board.opened(3, 2, 9, sink());
        assert_eq!((board.infos()[0].parent_window_id, board.infos()[0].offset_x), (2, 50.0));
        board.move_dialogs(2, 1);
        board.forget(2);
        assert_eq!((board.parent_of(3), board.infos()[0].offset_x), (Some(1), 150.0));
    }

    #[test]
    fn with_the_controls_only_a_window_with_a_stage_of_its_own_is_a_dialog() {
        let mut board = DialogBoard::default();
        board.note_frame(1, frame(0.0, 0.0, 800.0, 600.0));
        board.note_frame(2, frame(100.0, 100.0, 300.0, 200.0));
        board.note_frame(3, frame(150.0, 120.0, 100.0, 50.0));
        board.opened(3, 2, 9, sink());
        let infos = board.infos_with_staged(&[(2, 1)]);
        let places: Vec<_> = infos.iter().map(|info| (info.window_id, info.parent_window_id, info.offset_x)).collect();
        assert_eq!(places, [(2, 1, 100.0), (3, 1, 150.0)], "the menu over the settings window is in front of it");
    }

    #[test]
    fn a_dialog_without_its_parents_frame_is_not_listed_and_forgetting_gives_the_sink_back() {
        let mut board = DialogBoard::default();
        board.note_frame(2, frame(0.0, 0.0, 10.0, 10.0));
        board.opened(2, 1, 9, sink());
        assert!(board.infos().is_empty());
        assert!(board.forget(2).is_some());
        assert!(board.forget(2).is_none());
        assert!(board.sink_for_window(2).is_none());
    }

    #[test]
    fn a_dialog_whose_stream_came_back_keeps_its_place_in_the_order() {
        let mut board = DialogBoard::default();
        board.note_frame(1, frame(0.0, 0.0, 100.0, 100.0));
        for window in [2, 3] {
            board.note_frame(window, frame(10.0, 10.0, 20.0, 20.0));
            board.opened(window, 1, window * 10, sink());
        }
        board.opened(2, 1, 99, sink());
        let order: Vec<u32> = board.infos().iter().map(|info| info.window_id).collect();
        assert_eq!(order, [2, 3]);
        assert!(board.sink_for_stream(99).is_some() && board.sink_for_stream(20).is_none());
    }

    #[test]
    fn a_dialog_whose_parent_frame_is_unknown_still_follows_its_new_stream() {
        let mut board = DialogBoard::default();
        board.opened(2, 1, 9, sink());
        assert!(board.infos().is_empty());
        assert!(board.rebound(2, 12));
        assert!(board.sink_for_stream(12).is_some() && board.sink_for_stream(9).is_none());
        assert!(!board.rebound(5, 13));
    }
}
