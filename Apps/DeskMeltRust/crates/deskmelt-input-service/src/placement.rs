//! Where the helper has to run, and when it is started again.

use std::time::Duration;

/// The session at the PC's screen and its signed-in user, whose programs the helper's pipe is open to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub session: u32,
    pub user_sid: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Keep,
    /// Nobody is signed in at the screen (any more).
    Stop,
    /// Stop the helper that runs, if any, and start one here.
    Start(Placement),
}

/// `running`: the placement of the helper that is alive.
pub fn step(running: Option<&Placement>, wanted: Option<Placement>) -> Step {
    match (running, wanted) {
        (Some(running), Some(wanted)) if *running == wanted => Step::Keep,
        (None, None) => Step::Keep,
        (Some(_), None) => Step::Stop,
        (_, Some(wanted)) => Step::Start(wanted),
    }
}

/// A helper that ran this long did not fail at once: the count of failures starts again.
const HEALTHY: Duration = Duration::from_secs(60);

/// How long to wait before starting a helper again that could not be started or ended by itself.
#[derive(Default)]
pub struct Backoff {
    failures: u32,
}

impl Backoff {
    /// After a failure; `ran` is how long the helper was up.
    pub fn failed(&mut self, ran: Duration) -> Duration {
        self.failures = if ran >= HEALTHY { 1 } else { self.failures.saturating_add(1) };
        Duration::from_secs(1 << (self.failures - 1).min(5)).min(Duration::from_secs(30))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(session: u32, user: &str) -> Placement {
        Placement { session, user_sid: user.into() }
    }

    #[test]
    fn the_helper_follows_the_user_at_the_screen() {
        let (first, second) = (place(1, "a"), place(2, "b"));
        assert_eq!(step(None, None), Step::Keep);
        assert_eq!(step(None, Some(first.clone())), Step::Start(first.clone()));
        assert_eq!(step(Some(&first), Some(first.clone())), Step::Keep);
        assert_eq!(step(Some(&first), Some(second.clone())), Step::Start(second));
        // Another user in the same session: the pipe was open to the first one.
        assert_eq!(step(Some(&first), Some(place(1, "b"))), Step::Start(place(1, "b")));
        assert_eq!(step(Some(&first), None), Step::Stop);
    }

    #[test]
    fn a_helper_that_keeps_failing_is_started_less_often() {
        let mut backoff = Backoff::default();
        let waits: Vec<_> = (0..7).map(|_| backoff.failed(Duration::ZERO).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30]);
        assert_eq!(backoff.failed(HEALTHY).as_secs(), 1);
        assert_eq!(backoff.failed(Duration::ZERO).as_secs(), 2);
    }
}
