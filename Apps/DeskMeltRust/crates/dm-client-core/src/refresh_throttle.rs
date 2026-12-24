//! How often a client rebuilds what it shows of a connection (W-111, 2026-12-07). The driver reports a change for every
//! control message, and a file transfer brings one acknowledgement per 16 KiB (about 2,300 a second for a fast upload): the
//! Windows client rebuilt its main window for each one, its UI thread never got back to its messages and the window went
//! "Not Responding" for as long as the upload ran (a drop on it got the no-drop cursor). A change is shown at once when the
//! last rebuild of that connection is older than [`REFRESH_INTERVAL`]; otherwise it waits for the rest of the interval and
//! the changes in between become one rebuild.
//!
//! The caller has one timer for all connections. A change asks it to set the timer only when nothing earlier is set
//! (review 2026-12-08: Win32's `SetTimer` starts the wait again when it is set again, so a change every 0.4 ms that
//! set it each time kept the rebuild away for the whole upload), and a change that comes after its connection's wait
//! is over is shown at once, whether or not the timer has fired.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// The shortest time between two rebuilds of one connection.
pub const REFRESH_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug, Default)]
pub struct RefreshThrottle {
    refreshed_at: HashMap<u32, Instant>,
    pending: HashSet<u32>,
    /// When the caller's timer asks [`RefreshThrottle::due`], as last asked for (the time may be past: the timer is due).
    timer_at: Option<Instant>,
}

/// What to do about a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    /// Rebuild now.
    Now,
    /// The rebuild waits: set the timer to ask [`RefreshThrottle::due`] after this long (it replaces a later one).
    After(Duration),
    /// The rebuild waits for the timer that is set already: leave it as it is.
    Waiting,
}

impl RefreshThrottle {
    /// The connection `key` changed.
    pub fn changed(&mut self, key: u32, now: Instant) -> Refresh {
        let deadline = match self.refreshed_at.get(&key) {
            Some(&at) if now.saturating_duration_since(at) < REFRESH_INTERVAL => at + REFRESH_INTERVAL,
            _ => {
                self.pending.remove(&key);
                self.refreshed_at.insert(key, now);
                return Refresh::Now;
            }
        };
        self.pending.insert(key);
        if self.timer_at.is_some_and(|at| at <= deadline) {
            return Refresh::Waiting;
        }
        self.timer_at = Some(deadline);
        Refresh::After(deadline.saturating_duration_since(now))
    }

    /// The connections whose wait is over (they count as rebuilt now), and how long until the next one is, if any waits:
    /// the caller sets its timer for that.
    pub fn due(&mut self, now: Instant) -> (Vec<u32>, Option<Duration>) {
        let mut keys: Vec<u32> = self
            .pending
            .iter()
            .copied()
            .filter(|key| self.refreshed_at.get(key).is_none_or(|&at| now.saturating_duration_since(at) >= REFRESH_INTERVAL))
            .collect();
        keys.sort_unstable();
        for key in &keys {
            self.pending.remove(key);
            self.refreshed_at.insert(*key, now);
        }
        let next = self.next_wait(now);
        self.timer_at = next.map(|wait| now + wait);
        (keys, next)
    }

    /// A connection that is gone.
    pub fn forget(&mut self, key: u32) {
        self.refreshed_at.remove(&key);
        self.pending.remove(&key);
    }

    fn next_wait(&self, now: Instant) -> Option<Duration> {
        self.pending
            .iter()
            .map(|key| self.refreshed_at.get(key).map_or(Duration::ZERO, |&at| REFRESH_INTERVAL.saturating_sub(now.saturating_duration_since(at))))
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_change_is_shown_at_once() {
        let mut throttle = RefreshThrottle::default();
        let start = Instant::now();
        assert_eq!(throttle.changed(1, start), Refresh::Now);
        assert_eq!(throttle.changed(1, start + REFRESH_INTERVAL), Refresh::Now);
        assert_eq!(throttle.due(start + REFRESH_INTERVAL * 3), (Vec::new(), None));
    }

    #[test]
    fn a_flood_of_changes_becomes_one_rebuild_per_interval() {
        let mut throttle = RefreshThrottle::default();
        let start = Instant::now();
        assert_eq!(throttle.changed(1, start), Refresh::Now);
        // 2,300 a second: one change every 435 µs. The first one that waits sets the timer, the others leave it.
        let mut now = start + Duration::from_micros(435);
        assert_eq!(throttle.changed(1, now), Refresh::After(REFRESH_INTERVAL - Duration::from_micros(435)));
        for _ in 0..100 {
            now += Duration::from_micros(435);
            assert_eq!(throttle.changed(1, now), Refresh::Waiting);
        }
        assert_eq!(throttle.due(start + Duration::from_millis(30)), (Vec::new(), Some(Duration::from_millis(20))));
        assert_eq!(throttle.due(start + REFRESH_INTERVAL), (vec![1], None));
        assert_eq!(
            throttle.changed(1, start + REFRESH_INTERVAL + Duration::from_millis(1)),
            Refresh::After(REFRESH_INTERVAL - Duration::from_millis(1))
        );
    }

    #[test]
    fn a_flood_is_shown_every_interval_even_when_the_timer_never_fires() {
        // The UI thread busy with the changes (review 2026-12-08): the timer's message does not come in, but the
        // changes themselves show the connection once its wait is over.
        let mut throttle = RefreshThrottle::default();
        let start = Instant::now();
        assert_eq!(throttle.changed(1, start), Refresh::Now);
        let mut rebuilds = 0;
        let mut timers = 0;
        let mut now = start;
        for _ in 0..450 {
            now += Duration::from_micros(435);
            match throttle.changed(1, now) {
                Refresh::Now => rebuilds += 1,
                Refresh::After(_) => timers += 1,
                Refresh::Waiting => {}
            }
        }
        // About 196 ms: three more rebuilds (at 50, 100 and 150 ms) and one timer set, which is not set again.
        assert_eq!((rebuilds, timers), (3, 1));
    }

    #[test]
    fn connections_wait_on_their_own() {
        let mut throttle = RefreshThrottle::default();
        let start = Instant::now();
        assert_eq!(throttle.changed(1, start), Refresh::Now);
        assert_eq!(throttle.changed(2, start + Duration::from_millis(10)), Refresh::Now);
        assert_eq!(throttle.changed(1, start + Duration::from_millis(20)), Refresh::After(Duration::from_millis(30)));
        // Its wait ends later than the timer that is set: that timer stays.
        assert_eq!(throttle.changed(2, start + Duration::from_millis(20)), Refresh::Waiting);
        assert_eq!(throttle.due(start + REFRESH_INTERVAL), (vec![1], Some(Duration::from_millis(10))));
        assert_eq!(throttle.due(start + Duration::from_millis(60)), (vec![2], None));
    }

    #[test]
    fn an_earlier_wait_moves_the_timer_forward() {
        let mut throttle = RefreshThrottle::default();
        let start = Instant::now();
        assert_eq!(throttle.changed(2, start), Refresh::Now);
        assert_eq!(throttle.changed(1, start + Duration::from_millis(40)), Refresh::Now);
        assert_eq!(throttle.changed(1, start + Duration::from_millis(41)), Refresh::After(Duration::from_millis(49)));
        // Connection 2 waits only 9 ms more: the timer is set again, earlier.
        assert_eq!(throttle.changed(2, start + Duration::from_millis(41)), Refresh::After(Duration::from_millis(9)));
        assert_eq!(throttle.due(start + REFRESH_INTERVAL), (vec![2], Some(Duration::from_millis(40))));
    }

    #[test]
    fn a_forgotten_connection_is_not_due() {
        let mut throttle = RefreshThrottle::default();
        let start = Instant::now();
        throttle.changed(1, start);
        throttle.changed(1, start + Duration::from_millis(1));
        throttle.forget(1);
        assert_eq!(throttle.due(start + REFRESH_INTERVAL), (Vec::new(), None));
        assert_eq!(throttle.changed(1, start + Duration::from_millis(2)), Refresh::Now);
    }
}
