//! What a server does with the frames of a stream at each `StreamActivity` level (protocol 24). The Mac server's
//! `StreamActivity.holdsFrame` (DMProtocol) is the same rule.

use std::time::Duration;

use dm_protocol::StreamActivity;

// parity: P-stream-activity
/// The least time between two frames of a stream the client keeps in the background.
pub const BACKGROUND_FRAME_INTERVAL: Duration = Duration::from_millis(500);

/// A suspended stream still takes a capture this often, so that the picture to send on the way back is recent.
pub const SUSPENDED_CAPTURE_INTERVAL: Duration = Duration::from_secs(1);

/// The level a stream runs at: a minimized window sends nothing, whatever the client asked.
pub fn effective(requested: StreamActivity, is_minimized: bool) -> StreamActivity {
    if is_minimized { StreamActivity::Suspended } else { requested }
}

/// Whether a captured frame is kept for later instead of being encoded. A key frame that is due always goes out, so a
/// stream nobody watches can still be given a picture on request.
pub fn holds_frame(activity: StreamActivity, since_last_sent: Duration, needs_key_frame: bool) -> bool {
    if needs_key_frame {
        return false;
    }
    match activity {
        StreamActivity::Active => false,
        StreamActivity::Background => since_last_sent < BACKGROUND_FRAME_INTERVAL,
        StreamActivity::Suspended => true,
    }
}

/// The capture interval to ask for at each level, or `None` for the stream's own frame rate.
pub fn capture_interval(activity: StreamActivity) -> Option<Duration> {
    match activity {
        StreamActivity::Active => None,
        StreamActivity::Background => Some(BACKGROUND_FRAME_INTERVAL),
        StreamActivity::Suspended => Some(SUSPENDED_CAPTURE_INTERVAL),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [StreamActivity; 3] = [StreamActivity::Active, StreamActivity::Background, StreamActivity::Suspended];

    #[test]
    fn a_minimized_window_is_suspended_whatever_the_client_asked() {
        for activity in ALL {
            assert_eq!(effective(activity, true), StreamActivity::Suspended);
            assert_eq!(effective(activity, false), activity);
        }
    }

    #[test]
    fn an_active_stream_never_holds_frames() {
        assert!(!holds_frame(StreamActivity::Active, Duration::ZERO, false));
    }

    #[test]
    fn a_background_stream_waits_for_its_interval() {
        assert!(holds_frame(StreamActivity::Background, Duration::from_millis(100), false));
        assert!(!holds_frame(StreamActivity::Background, BACKGROUND_FRAME_INTERVAL, false));
        assert!(!holds_frame(StreamActivity::Background, Duration::from_secs(3), false));
    }

    #[test]
    fn a_suspended_stream_holds_everything() {
        assert!(holds_frame(StreamActivity::Suspended, Duration::from_secs(100), false));
    }

    #[test]
    fn a_key_frame_that_is_due_goes_out_at_every_level() {
        for activity in ALL {
            assert!(!holds_frame(activity, Duration::ZERO, true));
        }
    }

    #[test]
    fn only_the_levels_below_active_slow_the_capture() {
        assert_eq!(capture_interval(StreamActivity::Active), None);
        assert_eq!(capture_interval(StreamActivity::Background), Some(BACKGROUND_FRAME_INTERVAL));
        assert_eq!(capture_interval(StreamActivity::Suspended), Some(SUSPENDED_CAPTURE_INTERVAL));
    }
}
