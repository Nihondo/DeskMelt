//! What the session's threads share about the stage: which window is on it and which stream that is, how each stream is
//! described (the statistics and the decoder's counters are about the stream on the stage only), and the window the
//! server closed last. Several windows are open at once, as on the iPad; one of them is on the stage.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use dm_protocol::StreamActivity;

use dm_client_core::stage_activity::{self, Place, Viewing};
use dm_client_core::stats_meter::StatsMeter;

/// How a stream is shown in the counters and the statistics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    /// Codec and size in points, for the developer log.
    pub label: String,
    /// The picture size the codec starts with, in pixels.
    pub pixels: (i64, i64),
}

/// What arrived for each stream in the last interval, for the developer log: a window in the background should show far
/// fewer frames than the one on the stage (`setStreamActivity`).
#[derive(Default)]
pub struct TrafficLog {
    started: Option<Instant>,
    per_stream: HashMap<u32, (u32, usize)>,
}

/// One stream's share of an interval.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamTraffic {
    pub stream_id: u32,
    pub frames_per_second: f64,
    pub megabits_per_second: f64,
}

impl TrafficLog {
    const INTERVAL: Duration = Duration::from_secs(1);

    /// Counts a packet; returns the interval's traffic once it is over (streams in order of number).
    pub fn record(&mut self, stream_id: u32, bytes: usize, now: Instant) -> Option<Vec<StreamTraffic>> {
        let started = *self.started.get_or_insert(now);
        let entry = self.per_stream.entry(stream_id).or_default();
        entry.0 += 1;
        entry.1 += bytes;
        let elapsed = now.duration_since(started);
        if elapsed < Self::INTERVAL {
            return None;
        }
        let seconds = elapsed.as_secs_f64();
        let mut report: Vec<StreamTraffic> = self
            .per_stream
            .drain()
            .map(|(stream_id, (frames, bytes))| StreamTraffic {
                stream_id,
                frames_per_second: f64::from(frames) / seconds,
                megabits_per_second: bytes as f64 * 8.0 / seconds / 1e6,
            })
            .collect();
        report.sort_by_key(|traffic| traffic.stream_id);
        self.started = Some(now);
        Some(report)
    }
}

/// A window whose stream ended, with the window its stream was a child of: a Mac server's window with a close button that
/// was on a stage of its own goes back to that window (A-65). `seq` counts every close of the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ClosedWindow {
    pub seq: u32,
    pub window_id: u32,
    pub parent_window_id: Option<u32>,
}

/// How many closes are kept: a window and its children close together, and the app reads them all at its next look.
const KEPT_CLOSES: usize = 16;

#[derive(Default)]
pub struct StageShare {
    /// Frames and bytes of every stream, reported about once a second.
    pub traffic: Mutex<TrafficLog>,
    shown_window: Mutex<Option<u32>>,
    /// The stream on the stage (0: none; stream numbers start at 1).
    shown_stream: AtomicU32,
    infos: Mutex<HashMap<u32, StreamInfo>>,
    /// (count, the latest few) of the windows the server closed.
    closed: Mutex<(u32, VecDeque<ClosedWindow>)>,
    /// Whether the stage is on screen (false while the server list is shown), and whether the app is in the background.
    is_stage_visible: AtomicBool,
    is_app_in_background: AtomicBool,
    /// The app is in its Picture in Picture window (A-79): only the window on the stage is watched.
    is_in_picture_in_picture: AtomicBool,
    /// This device only works the server ("Headless Mode", A-76): no picture is watched.
    is_controls_only: AtomicBool,
    /// What each window was last told (a window not here is `Active`, the server's default).
    told: Mutex<HashMap<u32, StreamActivity>>,
    /// The window each dialog is drawn over (A-35): a dialog is as active as that window. It is the dialog's parent, or a
    /// child of that parent on a stage of its own that was shown when the dialog opened (a menu of a settings window).
    parents: Mutex<HashMap<u32, u32>>,
    /// The parent window of each child stream (a dialog, or a window on a stage of its own): the server gives a child its
    /// parent's level whenever the parent's is set, so the child is told again after its parent (P-child-stage).
    server_parents: Mutex<HashMap<u32, u32>>,
    pub meter: Mutex<StatsMeter>,
}

impl StageShare {
    /// The window the app asked to show: its stream goes on the stage as soon as it is up (or at once when it is).
    pub fn set_shown_window(&self, window_id: u32) {
        if let Ok(mut shown) = self.shown_window.lock() {
            *shown = Some(window_id);
        }
    }

    pub fn shown_window(&self) -> Option<u32> {
        self.shown_window.lock().ok().and_then(|shown| *shown)
    }

    pub fn shown_stream(&self) -> u32 {
        self.shown_stream.load(Ordering::Relaxed)
    }

    pub fn note_stream(&self, stream_id: u32, info: StreamInfo) {
        if let Ok(mut infos) = self.infos.lock() {
            infos.insert(stream_id, info);
        }
    }

    /// The stream goes on the stage: the statistics are about it from now on. Returns how it is described.
    pub fn put_on_stage(&self, stream_id: u32) -> Option<StreamInfo> {
        self.shown_stream.store(stream_id, Ordering::Relaxed);
        let info = self.infos.lock().ok().and_then(|infos| infos.get(&stream_id).cloned());
        if let (Some(info), Ok(mut meter)) = (&info, self.meter.lock()) {
            meter.set_pixel_size(info.pixels.0, info.pixels.1);
        }
        info
    }

    /// `window_id` is a dialog drawn over `host`.
    pub fn set_parent(&self, window_id: u32, host: u32) {
        if let Ok(mut parents) = self.parents.lock() {
            parents.insert(window_id, host);
        }
    }

    /// `window_id`'s stream is a child of `parent`'s on the server.
    pub fn set_server_parent(&self, window_id: u32, parent: u32) {
        if let Ok(mut parents) = self.server_parents.lock() {
            parents.insert(window_id, parent);
        }
    }

    pub fn server_parent(&self, window_id: u32) -> Option<u32> {
        self.server_parents.lock().ok().and_then(|parents| parents.get(&window_id).copied())
    }

    /// The dialogs drawn over `from` are drawn over `to` from now on (a window on a stage of its own went, its parent stays).
    pub fn move_dialogs(&self, from: u32, to: u32) {
        if let Ok(mut parents) = self.parents.lock() {
            parents.values_mut().filter(|host| **host == from).for_each(|host| *host = to);
        }
    }

    pub fn set_stage_visible(&self, is_visible: bool) {
        self.is_stage_visible.store(is_visible, Ordering::Relaxed);
    }

    pub fn set_app_in_background(&self, is_in_background: bool) {
        self.is_app_in_background.store(is_in_background, Ordering::Relaxed);
    }

    pub fn set_in_picture_in_picture(&self, is_in: bool) {
        self.is_in_picture_in_picture.store(is_in, Ordering::Relaxed);
    }

    pub fn set_controls_only(&self, is_on: bool) {
        self.is_controls_only.store(is_on, Ordering::Relaxed);
    }

    pub fn is_controls_only(&self) -> bool {
        self.is_controls_only.load(Ordering::Relaxed)
    }

    /// The windows whose level changed since they were last told, for the ones in `open_windows`: what to send now. The
    /// windows come first and their children after them: a child is told again when its parent was (the server has just
    /// given it the parent's level), and always the first time (it started with its parent's level, not the default).
    pub fn activity_changes(&self, open_windows: &[u32]) -> Vec<(u32, StreamActivity)> {
        let shown = self.shown_window();
        let viewing = if self.is_app_in_background.load(Ordering::Relaxed) {
            Viewing::Nothing
        } else if self.is_in_picture_in_picture.load(Ordering::Relaxed) {
            Viewing::PictureInPicture
        } else {
            Viewing::Stage
        };
        let is_controls_only = self.is_controls_only();
        let is_stage_visible = self.is_stage_visible.load(Ordering::Relaxed);
        let parents = self.parents.lock().map(|parents| parents.clone()).unwrap_or_default();
        let server_parents = self.server_parents.lock().map(|parents| parents.clone()).unwrap_or_default();
        let Ok(mut told) = self.told.lock() else { return Vec::new() };
        let (children, windows): (Vec<u32>, Vec<u32>) = open_windows.iter().partition(|id| server_parents.contains_key(id));
        let mut changes = Vec::new();
        let mut sent = HashSet::new();
        for window_id in windows.into_iter().chain(children) {
            let place = if shown == Some(window_id) {
                Place::Shown
            } else if shown.is_some() && parents.get(&window_id).copied() == shown {
                Place::Dialog
            } else {
                Place::Other
            };
            let activity = stage_activity::level(viewing, place, is_stage_visible, is_controls_only);
            let before = told.get(&window_id).copied();
            let must_tell = server_parents.get(&window_id).is_some_and(|parent| before.is_none() || sent.contains(parent));
            if must_tell || activity != before.unwrap_or_default() {
                told.insert(window_id, activity);
                changes.push((window_id, activity));
                sent.insert(window_id);
            }
        }
        changes
    }

    /// The stream ended (or was replaced after a reconnect).
    pub fn forget_stream(&self, stream_id: u32) {
        if let Ok(mut infos) = self.infos.lock() {
            infos.remove(&stream_id);
        }
        let _ = self.shown_stream.compare_exchange(stream_id, 0, Ordering::Relaxed, Ordering::Relaxed);
    }

    /// The window is no longer open here (stopped, or closed by the server).
    pub fn forget_window(&self, window_id: u32, stream_id: Option<u32>) {
        if let Some(stream_id) = stream_id {
            self.forget_stream(stream_id);
        }
        if let Ok(mut told) = self.told.lock() {
            told.remove(&window_id);
        }
        if let Ok(mut parents) = self.parents.lock() {
            parents.remove(&window_id);
        }
        if let Ok(mut parents) = self.server_parents.lock() {
            parents.remove(&window_id);
        }
        if let Ok(mut shown) = self.shown_window.lock()
            && *shown == Some(window_id)
        {
            *shown = None;
        }
    }

    /// The server closed this window, a child of `parent_window_id`'s: the app leaves the stage if it was on it (for the
    /// parent, when that is open).
    pub fn note_closed(&self, window_id: u32, parent_window_id: Option<u32>) {
        if let Ok(mut closed) = self.closed.lock() {
            closed.0 = closed.0.wrapping_add(1);
            let seq = closed.0;
            closed.1.push_back(ClosedWindow { seq, window_id, parent_window_id });
            while closed.1.len() > KEPT_CLOSES {
                closed.1.pop_front();
            }
        }
    }

    /// How many windows the server closed, and the latest few of them.
    pub fn closed(&self) -> (u32, Vec<ClosedWindow>) {
        self.closed.lock().map_or((0, Vec::new()), |closed| (closed.0, closed.1.iter().copied().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(width: i64) -> StreamInfo {
        StreamInfo { label: format!("H264 {width}x100 pt"), pixels: (width, 100) }
    }

    #[test]
    fn putting_a_stream_on_the_stage_describes_it() {
        let share = StageShare::default();
        share.note_stream(4, info(800));
        share.note_stream(5, info(400));
        assert_eq!(share.shown_stream(), 0);
        assert_eq!(share.put_on_stage(5), Some(info(400)));
        assert_eq!(share.shown_stream(), 5);
        assert_eq!(share.put_on_stage(4), Some(info(800)));
        assert_eq!(share.shown_stream(), 4);
        assert_eq!(share.put_on_stage(99), None, "a stream not known yet has no description");
    }

    #[test]
    fn forgetting_the_window_on_the_stage_clears_the_stage() {
        let share = StageShare::default();
        share.note_stream(4, info(800));
        share.set_shown_window(10);
        share.put_on_stage(4);
        share.forget_window(10, Some(4));
        assert_eq!(share.shown_window(), None);
        assert_eq!(share.shown_stream(), 0);
        assert_eq!(share.put_on_stage(4), None);
    }

    #[test]
    fn forgetting_another_window_leaves_the_stage_alone() {
        let share = StageShare::default();
        share.note_stream(4, info(800));
        share.note_stream(5, info(400));
        share.set_shown_window(10);
        share.put_on_stage(4);
        share.forget_window(11, Some(5));
        assert_eq!(share.shown_window(), Some(10));
        assert_eq!(share.shown_stream(), 4);
    }

    #[test]
    fn picture_in_picture_watches_only_the_window_on_the_stage() {
        let share = StageShare::default();
        share.set_stage_visible(true);
        share.set_shown_window(10);
        share.set_parent(12, 10);
        share.set_server_parent(12, 10);
        share.activity_changes(&[10, 11, 12]);
        share.set_in_picture_in_picture(true);
        assert_eq!(share.activity_changes(&[10, 11, 12]), [(11, StreamActivity::Suspended), (12, StreamActivity::Suspended)]);
        // Closed there, or the screen was locked: the app stops.
        share.set_app_in_background(true);
        assert_eq!(share.activity_changes(&[10, 11, 12]), [(10, StreamActivity::Suspended), (12, StreamActivity::Suspended)]);
        share.set_in_picture_in_picture(false);
        share.set_app_in_background(false);
        assert_eq!(
            share.activity_changes(&[10, 11, 12]),
            [(10, StreamActivity::Active), (11, StreamActivity::Background), (12, StreamActivity::Active)]
        );
    }

    #[test]
    fn only_what_changed_is_told() {
        let share = StageShare::default();
        share.set_stage_visible(true);
        share.set_shown_window(10);
        // A new window is Active to the server: the one on the stage needs nothing, the other is told it is in the background.
        assert_eq!(share.activity_changes(&[10, 11]), [(11, StreamActivity::Background)]);
        assert!(share.activity_changes(&[10, 11]).is_empty(), "nothing changed");
        share.set_shown_window(11);
        assert_eq!(
            share.activity_changes(&[10, 11]),
            [(10, StreamActivity::Background), (11, StreamActivity::Active)]
        );
    }

    #[test]
    fn no_picture_is_watched_with_the_controls_only() {
        let share = StageShare::default();
        share.set_stage_visible(true);
        share.set_shown_window(10);
        assert!(share.activity_changes(&[10]).is_empty());
        share.set_controls_only(true);
        assert_eq!(share.activity_changes(&[10, 11]), [(10, StreamActivity::Suspended), (11, StreamActivity::Suspended)]);
        share.set_controls_only(false);
        assert_eq!(share.activity_changes(&[10, 11]), [(10, StreamActivity::Active), (11, StreamActivity::Background)]);
    }

    #[test]
    fn hiding_the_stage_and_leaving_the_app_change_every_window() {
        let share = StageShare::default();
        share.set_stage_visible(true);
        share.set_shown_window(10);
        share.activity_changes(&[10, 11]);
        share.set_stage_visible(false);
        assert_eq!(share.activity_changes(&[10, 11]), [(10, StreamActivity::Background)]);
        share.set_app_in_background(true);
        assert_eq!(
            share.activity_changes(&[10, 11]),
            [(10, StreamActivity::Suspended), (11, StreamActivity::Suspended)]
        );
        share.set_app_in_background(false);
        share.set_stage_visible(true);
        assert_eq!(
            share.activity_changes(&[10, 11]),
            [(10, StreamActivity::Active), (11, StreamActivity::Background)]
        );
    }

    #[test]
    fn a_forgotten_window_is_told_afresh_when_it_comes_back() {
        let share = StageShare::default();
        share.set_stage_visible(true);
        share.set_shown_window(10);
        share.activity_changes(&[11]);
        share.forget_window(11, None);
        assert_eq!(share.activity_changes(&[11]), [(11, StreamActivity::Background)]);
    }

    #[test]
    fn the_traffic_of_each_stream_is_reported_once_an_interval() {
        let mut log = TrafficLog::default();
        let start = Instant::now();
        assert!(log.record(7, 12_500, start).is_none());
        assert!(log.record(8, 100, start + Duration::from_millis(500)).is_none());
        for step in 1..10 {
            assert!(log.record(7, 12_500, start + Duration::from_millis(50 * step)).is_none());
        }
        let report = log.record(7, 12_500, start + Duration::from_secs(1)).expect("reports");
        assert_eq!(report.len(), 2);
        assert_eq!(report[0].stream_id, 7);
        assert!((report[0].frames_per_second - 11.0).abs() < 0.01);
        assert!((report[0].megabits_per_second - 1.1).abs() < 0.01);
        assert_eq!(report[1].stream_id, 8);
        assert!((report[1].frames_per_second - 1.0).abs() < 0.01);
        // The next interval starts empty.
        assert!(log.record(8, 100, start + Duration::from_millis(1100)).is_none());
    }

    #[test]
    fn closed_windows_are_counted() {
        let share = StageShare::default();
        assert_eq!(share.closed(), (0, Vec::new()));
        share.note_closed(7, None);
        share.note_closed(8, Some(7));
        assert_eq!(
            share.closed(),
            (2, vec![ClosedWindow { seq: 1, window_id: 7, parent_window_id: None }, ClosedWindow { seq: 2, window_id: 8, parent_window_id: Some(7) }])
        );
        for window_id in 0..20 {
            share.note_closed(window_id, None);
        }
        let (count, kept) = share.closed();
        assert_eq!((count, kept.len(), kept[0].seq), (22, KEPT_CLOSES, 7), "only the latest are kept");
    }

    #[test]
    fn a_dialog_is_active_with_the_window_it_is_over() {
        let stage = StageShare::default();
        stage.set_stage_visible(true);
        stage.set_shown_window(1);
        for (dialog, parent) in [(2, 1), (4, 3)] {
            stage.set_parent(dialog, parent);
            stage.set_server_parent(dialog, parent);
        }
        let changes = stage.activity_changes(&[2, 1, 4, 3]);
        // A window not told yet is Active to the server: only the window that is not on the stage changes; a dialog is
        // always told the first time, after the windows.
        assert_eq!(
            changes,
            [(3, StreamActivity::Background), (2, StreamActivity::Active), (4, StreamActivity::Background)]
        );
    }

    #[test]
    fn a_child_is_told_again_after_its_parent() {
        // P (1) has a settings window C (2) on a stage of its own, and a menu (3) of C drawn over C.
        let stage = StageShare::default();
        stage.set_stage_visible(true);
        stage.set_shown_window(2);
        stage.set_server_parent(2, 1);
        stage.set_server_parent(3, 1);
        stage.set_parent(3, 2);
        assert_eq!(
            stage.activity_changes(&[2, 3, 1]),
            [(1, StreamActivity::Background), (2, StreamActivity::Active), (3, StreamActivity::Active)],
            "P's level reaches its children on the server, so they are told theirs after it"
        );
        assert!(stage.activity_changes(&[1, 2, 3]).is_empty());
        // Back to P: P is Active (which the server gives to C and the menu too), then C goes to the background.
        stage.set_shown_window(1);
        assert_eq!(
            stage.activity_changes(&[1, 2, 3]),
            [(1, StreamActivity::Active), (2, StreamActivity::Background), (3, StreamActivity::Background)]
        );
    }

    #[test]
    fn the_dialogs_of_a_window_that_went_move_to_its_parent() {
        let stage = StageShare::default();
        stage.set_stage_visible(true);
        stage.set_shown_window(1);
        stage.set_parent(3, 2);
        stage.move_dialogs(2, 1);
        assert!(stage.activity_changes(&[3]).is_empty(), "the menu is over the window on the stage now, and Active");
    }
}
