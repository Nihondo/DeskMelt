//! What the Windows server decides for each connection about control of administrator windows and User Account Control
//! prompts (W-136): the user's consent, whether the input helper is there, and what a display's stream captures while
//! Windows shows its secure desktop. The Windows calls are in the server; everything here can be tested on any machine.

use std::sync::Mutex;

/// The consent of one connection's user. It holds only while the control is offered to that connection: the clients forget it
/// when it no longer is, and ask anew.
#[derive(Debug, Default)]
pub struct Consent(Mutex<Flags>);

#[derive(Debug, Default)]
struct Flags {
    is_offered: bool,
    is_given: bool,
}

impl Consent {
    /// Whether this PC offers the control now. True: that took back the consent.
    pub fn offer(&self, is_offered: bool) -> bool {
        let mut flags = self.0.lock().unwrap();
        flags.is_offered = is_offered;
        !is_offered && std::mem::take(&mut flags.is_given)
    }

    /// The client's answer (`setElevatedInput`), and what holds after it: an answer that crossed with the end of the offer
    /// gives nothing.
    pub fn give(&self, is_given: bool) -> bool {
        let mut flags = self.0.lock().unwrap();
        flags.is_given = is_given && flags.is_offered;
        flags.is_given
    }

    pub fn is_given(&self) -> bool {
        self.0.lock().unwrap().is_given
    }
}

/// Whether the input helper counts as there. The service starts it again when it ended or the session at the screen
/// changed: gone for a moment must not take back every consent.
#[derive(Debug, Default)]
pub struct HelperPresence {
    /// Looks since it was last seen; `None`: never seen.
    misses: Option<u32>,
}

impl HelperPresence {
    /// Looks in a row that may miss it, one a second.
    const GRACE: u32 = 3;

    pub fn look(&mut self, is_there: bool) -> bool {
        self.misses = if is_there { Some(0) } else { self.misses.map(|misses| misses.saturating_add(1)) };
        self.misses.is_some_and(|misses| misses <= Self::GRACE)
    }
}

/// What the capture of a display's stream was made for. A capture gets no pictures of a desktop shown after it was made
/// (W-104), so each change takes a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayCapture {
    /// The user's desktop.
    User,
    /// A User Account Control prompt on the secure desktop.
    Prompt,
    /// Nothing: the secure desktop, which this connection may not see any more, took the place of a prompt it could see.
    Nothing,
    /// The secure desktop, which was up when the stream started.
    Opened,
}

impl DisplayCapture {
    /// What to capture now. `may_show_prompt`: the control is on for this connection, and the secure desktop is not the lock
    /// screen.
    pub fn next(self, is_secure_desktop_shown: bool, may_show_prompt: bool) -> Self {
        match self {
            _ if !is_secure_desktop_shown => Self::User,
            _ if may_show_prompt => Self::Prompt,
            Self::Prompt | Self::Nothing => Self::Nothing,
            Self::User | Self::Opened => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_consent_lasts_as_long_as_the_offer() {
        let consent = Consent::default();
        assert!(!consent.give(true), "nothing was offered");
        assert!(!consent.offer(true));
        assert!(!consent.is_given());
        assert!(consent.give(true));
        assert!(!consent.offer(true), "the same offer changes nothing");
        assert!(consent.is_given());
        // Turned off at the PC and on again: asked anew.
        assert!(consent.offer(false));
        assert!(!consent.is_given());
        assert!(!consent.give(true), "it crossed with the end of the offer");
        assert!(!consent.offer(true));
        assert!(!consent.is_given());
        assert!(consent.give(true));
        assert!(!consent.give(false));
        assert!(!consent.offer(false));
    }

    #[test]
    fn a_helper_that_starts_again_was_not_gone() {
        let mut presence = HelperPresence::default();
        assert!(!presence.look(false), "never there");
        assert!(presence.look(true));
        assert!((0..HelperPresence::GRACE).all(|_| presence.look(false)));
        assert!(presence.look(true));
        assert!((0..HelperPresence::GRACE).all(|_| presence.look(false)));
        assert!(!presence.look(false));
        assert!(!presence.look(false));
        assert!(presence.look(true));
    }

    #[test]
    fn the_secure_desktop_is_captured_only_for_a_prompt_that_may_be_shown() {
        use DisplayCapture::*;
        assert_eq!(User.next(false, false), User);
        // Without the consent, or the lock screen: the old capture stays, which gets no pictures of it.
        assert_eq!(User.next(true, false), User);
        assert_eq!(User.next(true, true), Prompt);
        assert_eq!(Prompt.next(true, true), Prompt);
        assert_eq!(Prompt.next(false, true), User);
        // The PC was locked with the prompt up, or the consent taken back; and given again.
        assert_eq!(Prompt.next(true, false), Nothing);
        assert_eq!(Nothing.next(true, false), Nothing);
        assert_eq!(Nothing.next(true, true), Prompt);
        assert_eq!(Nothing.next(false, false), User);
        // Opened while it was up: left as it is, and made again for the user's desktop.
        assert_eq!(Opened.next(true, false), Opened);
        assert_eq!(Opened.next(true, true), Prompt);
        assert_eq!(Opened.next(false, false), User);
    }
}
