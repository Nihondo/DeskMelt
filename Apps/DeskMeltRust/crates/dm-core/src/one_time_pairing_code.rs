//! `DMTransport/OneTimePairingCode.swift`: the six-digit code a server shows while its "Pair with Code" display is
//! open (G-94). A client that sends it in `hello` instead of the pairing code is let in once and gets the pairing code
//! in `helloAck`, which it keeps.
//!
//! One value is one display: the server makes it when the display opens and drops it when the display closes, so a
//! code shown no more passes no more. Times are seconds on any clock that only goes forward.

use crate::pairing;

/// A code is replaced by a new one every minute.
pub const LIFETIME: f64 = 60.0;
/// A code still passes this long after it was replaced, so one typed in its last seconds is not refused.
pub const GRACE: f64 = 10.0;
/// Wrong tries per display; the last one locks it until a new display is opened.
pub const MAX_FAILURES: u32 = 5;
/// A display left open closes after five minutes.
pub const MAX_OPEN: f64 = 300.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    Wrong,
    Expired,
    TooManyAttempts,
    NotShown,
}

// parity: P-one-time-pairing-code
#[derive(Clone, Debug, PartialEq)]
pub struct OneTimePairingCode {
    code: String,
    issued_at: f64,
    opened_at: f64,
    failures: u32,
    is_used: bool,
    previous: Option<String>,
    previous_until: f64,
}

impl OneTimePairingCode {
    pub fn with_code(code: String, now: f64) -> Self {
        Self { code, issued_at: now, opened_at: now, failures: 0, is_used: false, previous: None, previous_until: 0.0 }
    }

    pub fn new(now: f64) -> Self {
        Self::with_code(generate(), now)
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn is_used(&self) -> bool {
        self.is_used
    }

    pub fn is_locked(&self) -> bool {
        self.failures >= MAX_FAILURES
    }

    /// Compares in constant time. A code that passes is used up; a wrong one counts towards the lock.
    pub fn check(&mut self, candidate: &str, now: f64) -> Outcome {
        if self.is_used {
            return Outcome::NotShown;
        }
        if self.is_locked() {
            return Outcome::TooManyAttempts;
        }
        if self.is_open_too_long(now) {
            return Outcome::Expired;
        }
        let is_current = pairing::matches(candidate, &self.code);
        let is_previous = self.previous.as_deref().is_some_and(|previous| pairing::matches(candidate, previous));
        if is_current || is_previous {
            let until = if is_current { self.issued_at + LIFETIME + GRACE } else { self.previous_until };
            if now >= until {
                return Outcome::Expired;
            }
            self.is_used = true;
            return Outcome::Accepted;
        }
        self.failures += 1;
        if self.is_locked() { Outcome::TooManyAttempts } else { Outcome::Wrong }
    }

    /// Replaces the code once its minute is over, keeping the minute boundaries of the display. Returns whether it did.
    pub fn renew_if_due(&mut self, now: f64, make_code: impl FnOnce() -> String) -> bool {
        if self.is_used || self.is_locked() {
            return false;
        }
        let elapsed = now - self.issued_at;
        if elapsed < LIFETIME {
            return false;
        }
        self.previous = Some(std::mem::take(&mut self.code));
        self.previous_until = self.issued_at + LIFETIME + GRACE;
        self.issued_at += (elapsed / LIFETIME).floor() * LIFETIME;
        self.code = make_code();
        true
    }

    /// Seconds until the code is replaced.
    pub fn remaining(&self, now: f64) -> f64 {
        (self.issued_at + LIFETIME - now).max(0.0)
    }

    pub fn is_open_too_long(&self, now: f64) -> bool {
        now >= self.opened_at + MAX_OPEN
    }
}

/// Whether a `hello`'s code is meant as a six-digit code rather than the pairing code (16 characters).
pub fn is_short_code(candidate: &str) -> bool {
    let normalized = pairing::normalized(candidate);
    normalized.len() == 6 && normalized.bytes().all(|byte| byte.is_ascii_digit())
}

/// Six random digits.
pub fn generate() -> String {
    loop {
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes).expect("the system random number generator failed");
        if let Some(code) = from_random(u32::from_ne_bytes(bytes)) {
            return code;
        }
    }
}

/// Six digits from a random number, or `None` to draw again: values from 4,294,000,000 up would make the low codes
/// more likely than the others.
pub fn from_random(value: u32) -> Option<String> {
    (value < 4_294_000_000).then(|| format!("{:06}", value % 1_000_000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_six_digits() {
        let code = generate();
        assert_eq!(code.len(), 6);
        assert!(is_short_code(&code));
    }
}
