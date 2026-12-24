//! Power/idle policy, independent of Windows. The owning worker supplies the OS backend and drops its lease on that
//! same thread; no raw TCP connection or unauthenticated discovery probe creates demand.

use std::time::Duration;

pub const DEFAULT_ACTIVITY_INTERVAL: Duration = Duration::from_secs(30);

/// Keep pulses comfortably before the configured screen saver, while retaining the Mac server's 30-second default.
pub fn activity_interval(screen_saver_timeout: Option<Duration>) -> Duration {
    screen_saver_timeout.filter(|timeout| !timeout.is_zero()).map_or(DEFAULT_ACTIVITY_INTERVAL, |timeout| {
        (timeout / 2).clamp(Duration::from_secs(1), DEFAULT_ACTIVITY_INTERVAL)
    })
}

/// GetLastInputInfo uses a wrapping 32-bit clock and may report a future timestamp from another injector. Treat the
/// ambiguous half of the clock range as unknown rather than manufacturing a very long idle interval.
pub fn idle_duration(now: u32, last_input: u32) -> Option<Duration> {
    let elapsed = now.wrapping_sub(last_input);
    (elapsed <= i32::MAX as u32).then(|| Duration::from_millis(u64::from(elapsed)))
}

#[derive(Clone, Copy)]
pub struct Request {
    pub has_authenticated_clients: bool,
    pub keeps_unlocked: bool,
    /// All platform checks succeeded: an unlocked interactive Default desktop and no OS block/input gesture.
    pub can_reset_idle: bool,
    pub idle: Duration,
    pub activity_interval: Duration,
}

/// OS calls are injected so transitions, failures and cleanup can be verified without touching a desktop.
pub trait Backend {
    fn set_required(&mut self, required: bool) -> bool;
    fn declare_activity(&mut self) -> bool;
}

pub struct Lease<B: Backend> {
    backend: B,
    is_required: bool,
    last_activity_attempt: Option<Duration>,
}

impl<B: Backend> Lease<B> {
    pub fn new(backend: B) -> Self {
        Self { backend, is_required: false, last_activity_attempt: None }
    }

    /// Take a fresh snapshot on each tick. Failed power transitions retry; failed input attempts retain their spacing.
    pub fn update(&mut self, request: Request, now: Duration) {
        let wanted = request.has_authenticated_clients || request.keeps_unlocked;
        if wanted != self.is_required && self.backend.set_required(wanted) { self.is_required = wanted; }
        if !wanted {
            self.last_activity_attempt = None;
            return;
        }
        let interval = request.activity_interval.max(Duration::from_secs(1));
        if request.can_reset_idle && request.idle >= interval
            && self.last_activity_attempt.is_none_or(|last| now.saturating_sub(last) >= interval)
        {
            self.last_activity_attempt = Some(now);
            self.backend.declare_activity();
        }
    }
}

impl<B: Backend> Drop for Lease<B> {
    fn drop(&mut self) {
        if self.is_required { self.backend.set_required(false); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone)]
    struct Fake {
        calls: Rc<RefCell<Vec<&'static str>>>,
        failures: Rc<RefCell<usize>>,
    }

    impl Fake {
        fn new() -> Self { Self { calls: Default::default(), failures: Default::default() } }
    }

    impl Backend for Fake {
        fn set_required(&mut self, required: bool) -> bool {
            self.calls.borrow_mut().push(if required { "acquire" } else { "release" });
            let mut failures = self.failures.borrow_mut();
            if *failures > 0 { *failures -= 1; false } else { true }
        }
        fn declare_activity(&mut self) -> bool { self.calls.borrow_mut().push("activity"); false }
    }

    fn request(clients: bool, keeps: bool) -> Request {
        Request { has_authenticated_clients: clients, keeps_unlocked: keeps, can_reset_idle: true,
            idle: Duration::from_secs(60), activity_interval: DEFAULT_ACTIVITY_INTERVAL }
    }

    #[test]
    fn only_authenticated_clients_or_the_setting_create_demand() {
        for (clients, keeps, active) in [(false, false, false), (true, false, true), (false, true, true), (true, true, true)] {
            let backend = Fake::new();
            { let mut lease = Lease::new(backend.clone()); lease.update(request(clients, keeps), Duration::ZERO); }
            assert_eq!(*backend.calls.borrow(), if active { vec!["acquire", "activity", "release"] } else { vec![] });
        }
    }

    #[test]
    fn disconnect_and_setting_changes_keep_one_request_until_the_last_reason_ends() {
        let backend = Fake::new();
        let mut lease = Lease::new(backend.clone());
        for (clients, keeps) in [(true, false), (true, true), (false, true), (false, false)] {
            lease.update(request(clients, keeps), Duration::ZERO);
        }
        drop(lease);
        assert_eq!(*backend.calls.borrow(), ["acquire", "activity", "release"]);
    }

    #[test]
    fn locked_unknown_blocked_or_captured_desktops_get_no_activity_but_keep_the_power_request() {
        let backend = Fake::new();
        let mut lease = Lease::new(backend.clone());
        let mut blocked = request(true, false);
        blocked.can_reset_idle = false;
        lease.update(blocked, Duration::ZERO);
        lease.update(blocked, Duration::from_secs(120));
        assert_eq!(*backend.calls.borrow(), ["acquire"]);
        lease.update(request(true, false), Duration::from_secs(121));
        assert_eq!(*backend.calls.borrow(), ["acquire", "activity"]);
    }

    #[test]
    fn real_input_and_retry_spacing_prevent_repeated_synthetic_activity() {
        let backend = Fake::new();
        let mut lease = Lease::new(backend.clone());
        let mut active = request(true, false);
        active.idle = Duration::from_secs(1);
        lease.update(active, Duration::ZERO);
        active.idle = Duration::from_secs(60);
        lease.update(active, Duration::from_secs(30));
        // Even a failing activity backend is not retried each tick.
        lease.update(active, Duration::from_secs(31));
        lease.update(active, Duration::from_secs(59));
        lease.update(active, Duration::from_secs(60));
        assert_eq!(*backend.calls.borrow(), ["acquire", "activity", "activity"]);
    }

    #[test]
    fn failed_acquire_and_release_are_retried_without_claiming_success() {
        let backend = Fake::new();
        *backend.failures.borrow_mut() = 1;
        let mut lease = Lease::new(backend.clone());
        let mut active = request(true, false);
        active.can_reset_idle = false;
        lease.update(active, Duration::ZERO);
        lease.update(active, Duration::from_secs(1));
        *backend.failures.borrow_mut() = 1;
        lease.update(request(false, false), Duration::from_secs(2));
        lease.update(request(false, false), Duration::from_secs(3));
        drop(lease);
        assert_eq!(*backend.calls.borrow(), ["acquire", "acquire", "release", "release"]);
    }

    #[test]
    fn drop_releases_a_live_lease_even_if_idle_resets_have_never_been_allowed() {
        let backend = Fake::new();
        let mut active = request(false, true);
        active.can_reset_idle = false;
        { let mut lease = Lease::new(backend.clone()); lease.update(active, Duration::ZERO); }
        assert_eq!(*backend.calls.borrow(), ["acquire", "release"]);
    }

    #[test]
    fn activity_interval_uses_a_shorter_screen_saver_and_has_a_bounded_default() {
        assert_eq!(activity_interval(None), Duration::from_secs(30));
        assert_eq!(activity_interval(Some(Duration::ZERO)), Duration::from_secs(30));
        assert_eq!(activity_interval(Some(Duration::from_secs(20))), Duration::from_secs(10));
        assert_eq!(activity_interval(Some(Duration::from_secs(1))), Duration::from_secs(1));
        assert_eq!(activity_interval(Some(Duration::from_secs(600))), Duration::from_secs(30));
    }

    #[test]
    fn last_input_clock_wrap_is_preserved_but_future_timestamps_are_unknown() {
        assert_eq!(idle_duration(10_000, 9_000), Some(Duration::from_secs(1)));
        assert_eq!(idle_duration(20, u32::MAX - 9), Some(Duration::from_millis(30)));
        assert_eq!(idle_duration(10_000, 10_001), None);
    }
}
