//! The six-digit code on show while the "Pair with Code" window is open (G-94), as the Mac server's `OneTimePairing`.
//! A client that sends it in `hello` is let in once and gets the pairing code in `helloAck`. The window (on the tray's
//! UI thread) opens, renews and closes it; sessions check it on their own threads.

use std::sync::Mutex;
use std::time::Instant;

use dm_core::one_time_pairing_code::{OneTimePairingCode, Outcome};

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub code: OneTimePairingCode,
    /// Set once the client that used the code was let in.
    pub paired_device: Option<String>,
}

pub struct OneTimeCodeSlot {
    origin: Instant,
    shown: Mutex<Option<Shown>>,
}

impl Default for OneTimeCodeSlot {
    fn default() -> Self {
        Self { origin: Instant::now(), shown: Mutex::new(None) }
    }
}

impl OneTimeCodeSlot {
    pub fn now(&self) -> f64 {
        self.origin.elapsed().as_secs_f64()
    }

    /// A new code (also for "Show New Code": wrong tries start again).
    pub fn open(&self) {
        self.open_with(OneTimePairingCode::new(self.now()));
    }

    pub fn open_with(&self, code: OneTimePairingCode) {
        *self.shown.lock().unwrap() = Some(Shown { code, paired_device: None });
    }

    pub fn close(&self) {
        *self.shown.lock().unwrap() = None;
    }

    /// A code that passes is used up at once, even if the Tailscale user check refuses the client afterwards: two
    /// clients can never both come in with it.
    pub fn check(&self, candidate: &str) -> Outcome {
        self.check_at(candidate, self.now())
    }

    pub fn check_at(&self, candidate: &str, now: f64) -> Outcome {
        match self.shown.lock().unwrap().as_mut() {
            Some(shown) => shown.code.check(candidate, now),
            None => Outcome::NotShown,
        }
    }

    /// The client that used the code was let in (`device`) or refused (`None`, which closes the window).
    pub fn finish(&self, device: Option<&str>) {
        let mut shown = self.shown.lock().unwrap();
        if !shown.as_ref().is_some_and(|shown| shown.code.is_used()) {
            return;
        }
        match device {
            Some(device) => {
                if let Some(shown) = shown.as_mut() {
                    shown.paired_device = Some(device.to_owned());
                }
            }
            None => *shown = None,
        }
    }

    /// What the window draws, after renewing a code whose minute is over; `None` once it is closed.
    pub fn current(&self) -> Option<Shown> {
        self.current_at(self.now())
    }

    pub fn current_at(&self, now: f64) -> Option<Shown> {
        let mut shown = self.shown.lock().unwrap();
        let shown = shown.as_mut()?;
        shown.code.renew_if_due(now, dm_core::one_time_pairing_code::generate);
        Some(shown.clone())
    }

    pub fn is_open(&self) -> bool {
        self.shown.lock().unwrap().is_some()
    }
}

/// The localization key of what a client is told when its six digits do not pass.
pub fn refusal_key(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Expired => "error.one_time_code_expired",
        Outcome::TooManyAttempts => "error.one_time_code_locked",
        Outcome::NotShown => "error.one_time_code_not_shown",
        Outcome::Wrong | Outcome::Accepted => "error.one_time_code_wrong",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot_with(code: &str) -> OneTimeCodeSlot {
        let slot = OneTimeCodeSlot::default();
        slot.open_with(OneTimePairingCode::with_code(code.to_owned(), 0.0));
        slot
    }

    #[test]
    fn nothing_passes_while_closed() {
        let slot = OneTimeCodeSlot::default();
        assert_eq!(slot.check_at("123456", 1.0), Outcome::NotShown);
        assert_eq!(slot.current_at(1.0), None);
    }

    #[test]
    fn a_code_passes_once_and_names_the_device_after_the_check() {
        let slot = slot_with("123456");
        assert_eq!(slot.check_at("123 456", 1.0), Outcome::Accepted);
        assert_eq!(slot.current_at(1.5).unwrap().paired_device, None);
        slot.finish(Some("iPad"));
        assert_eq!(slot.current_at(2.0).unwrap().paired_device.as_deref(), Some("iPad"));
        assert_eq!(slot.check_at("123456", 2.0), Outcome::NotShown);
    }

    #[test]
    fn a_refused_client_closes_the_code() {
        let slot = slot_with("123456");
        assert_eq!(slot.check_at("123456", 1.0), Outcome::Accepted);
        slot.finish(None);
        assert!(!slot.is_open());
    }

    #[test]
    fn finishing_without_a_used_code_changes_nothing() {
        let slot = slot_with("123456");
        slot.finish(None);
        slot.finish(Some("iPad"));
        let shown = slot.current_at(1.0).unwrap();
        assert_eq!(shown.paired_device, None);
        assert_eq!(shown.code.code(), "123456");
    }

    #[test]
    fn the_window_renews_the_code_and_the_old_one_keeps_its_grace() {
        let slot = slot_with("123456");
        let renewed = slot.current_at(60.0).unwrap();
        assert_eq!(renewed.code.remaining(60.0), 60.0, "a new minute began");
        assert_eq!(slot.check_at("123456", 65.0), Outcome::Accepted);
    }

    #[test]
    fn refusals_have_their_own_sentences() {
        assert_eq!(refusal_key(Outcome::Expired), "error.one_time_code_expired");
        assert_eq!(refusal_key(Outcome::TooManyAttempts), "error.one_time_code_locked");
        assert_eq!(refusal_key(Outcome::NotShown), "error.one_time_code_not_shown");
        assert_eq!(refusal_key(Outcome::Wrong), "error.one_time_code_wrong");
    }
}
