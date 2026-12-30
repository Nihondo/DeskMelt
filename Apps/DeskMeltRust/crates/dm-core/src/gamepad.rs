//! A client's game controller reproduced by a virtual one (G-45, protocol 19): `GamepadPacket` to the report of an
//! Xbox 360 pad, and what to do with the virtual pad when packets come, the window is gone or the screen is locked.
//! Nothing here knows the driver: `serve` runs on the session's gamepad thread and carries out the `Action`s with a
//! `Backend` (ViGEmBus in the server, a recording one in the tests).

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use dm_protocol::{GamepadPacket, RemoteSessionState};
use dm_protocol::gamepad::buttons;

/// How long a pad nobody sends stays plugged in. A game that sees its controller disappear may pause or show a
/// warning, and the pad comes back as soon as the client's window has the input again.
pub const REMOVAL_GRACE: Duration = Duration::from_secs(10);

/// How long to wait before plugging in again after the backend failed, so that a driver that is gone is not asked
/// (and the failure logged) for every packet.
pub const RETRY_INTERVAL: Duration = Duration::from_secs(5);

/// How often `serve` logs the packets' delay while they come.
const LOG_INTERVAL: Duration = Duration::from_secs(10);

/// `XUSB_REPORT` / `XINPUT_GAMEPAD`: what an Xbox 360 pad reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XusbReport {
    /// Bits of `xusb::*`.
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    /// -32768…32767, right and up positive.
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

/// `XUSB_GAMEPAD_*` (the same bits as `XINPUT_GAMEPAD_*`).
pub mod xusb {
    pub const DPAD_UP: u16 = 0x0001;
    pub const DPAD_DOWN: u16 = 0x0002;
    pub const DPAD_LEFT: u16 = 0x0004;
    pub const DPAD_RIGHT: u16 = 0x0008;
    pub const START: u16 = 0x0010;
    pub const BACK: u16 = 0x0020;
    pub const LEFT_THUMB: u16 = 0x0040;
    pub const RIGHT_THUMB: u16 = 0x0080;
    pub const LEFT_SHOULDER: u16 = 0x0100;
    pub const RIGHT_SHOULDER: u16 = 0x0200;
    pub const GUIDE: u16 = 0x0400;
    pub const A: u16 = 0x1000;
    pub const B: u16 = 0x2000;
    pub const X: u16 = 0x4000;
    pub const Y: u16 = 0x8000;
}

const BUTTONS: [(u32, u16); 15] = [
    (buttons::A, xusb::A),
    (buttons::B, xusb::B),
    (buttons::X, xusb::X),
    (buttons::Y, xusb::Y),
    (buttons::LEFT_SHOULDER, xusb::LEFT_SHOULDER),
    (buttons::RIGHT_SHOULDER, xusb::RIGHT_SHOULDER),
    (buttons::BACK, xusb::BACK),
    (buttons::START, xusb::START),
    (buttons::GUIDE, xusb::GUIDE),
    (buttons::LEFT_STICK, xusb::LEFT_THUMB),
    (buttons::RIGHT_STICK, xusb::RIGHT_THUMB),
    (buttons::DPAD_UP, xusb::DPAD_UP),
    (buttons::DPAD_DOWN, xusb::DPAD_DOWN),
    (buttons::DPAD_LEFT, xusb::DPAD_LEFT),
    (buttons::DPAD_RIGHT, xusb::DPAD_RIGHT),
];

impl XusbReport {
    pub const NEUTRAL: Self =
        Self { buttons: 0, left_trigger: 0, right_trigger: 0, thumb_lx: 0, thumb_ly: 0, thumb_rx: 0, thumb_ry: 0 };

    /// The values of a packet. Buttons this pad does not have are dropped; the triggers lose their low byte, rounded
    /// to the nearest.
    pub fn from_packet(packet: &GamepadPacket) -> Self {
        let buttons =
            BUTTONS.iter().filter(|(bit, _)| packet.buttons & bit != 0).fold(0, |all, (_, button)| all | button);
        Self {
            buttons,
            left_trigger: trigger(packet.left_trigger),
            right_trigger: trigger(packet.right_trigger),
            thumb_lx: packet.left_stick_x,
            thumb_ly: packet.left_stick_y,
            thumb_rx: packet.right_stick_x,
            thumb_ry: packet.right_stick_y,
        }
    }
}

/// `XINPUT_GAMEPAD_*` bits (what `XInputGetState` reports) as `dm_protocol::gamepad::buttons`, the bits the wire and the
/// key mapping use: the reverse of the table a Windows server feeds its virtual pad with.
pub fn wire_buttons_from_xinput(xinput: u16) -> u32 {
    BUTTONS.iter().filter(|(_, button)| xinput & button != 0).fold(0, |all, (bit, _)| all | bit)
}

/// 0…65535 to 0…255, to the nearest (65535 / 255 = 257).
fn trigger(value: u16) -> u8 {
    ((u32::from(value) + 128) / 257) as u8
}

/// What the thread that owns the virtual pad does next, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    PlugIn,
    Report(XusbReport),
    Unplug,
}

/// Right after it is plugged in, XInput shows a pad of ViGEmBus with values left from an earlier one, and a neutral
/// report alone does not clear them (spike S26): a report that differs, then the neutral one, does.
const WAKE: XusbReport = XusbReport { thumb_lx: 1, ..XusbReport::NEUTRAL };

/// One session's virtual pad: which window of the client sends it, what it holds, and when it is removed.
#[derive(Debug, Default)]
pub struct Pad {
    /// The stream whose window sends the pad, while one does.
    owner: Option<u32>,
    /// What the client's pad holds.
    wanted: XusbReport,
    /// The screen is locked or the session is not on the console: the virtual pad holds nothing.
    is_blocked: bool,
    is_plugged: bool,
    /// What the virtual pad was told last.
    reported: XusbReport,
    /// When to unplug it, while nothing is sent to it.
    remove_at: Option<Instant>,
    /// Not to be plugged in before this, after the backend failed.
    retry_at: Option<Instant>,
}

impl Pad {
    /// A state packet for the window of `stream_id`.
    pub fn state(&mut self, stream_id: u32, report: XusbReport, now: Instant) -> Vec<Action> {
        self.owner = Some(stream_id);
        self.wanted = report;
        self.sync(now)
    }

    /// The client stopped sending the pad to this window (a detach packet), or the stream ended. Something about
    /// another window than the one that sends the pad changes nothing.
    pub fn detach(&mut self, stream_id: u32, now: Instant) -> Vec<Action> {
        if self.owner != Some(stream_id) {
            return Vec::new();
        }
        self.owner = None;
        self.wanted = XusbReport::NEUTRAL;
        self.sync(now)
    }

    /// The screen was locked or unlocked. Locked, the pad holds nothing whatever the client sends; what the client
    /// holds then is applied when the screen is unlocked.
    pub fn set_blocked(&mut self, is_blocked: bool, now: Instant) -> Vec<Action> {
        self.is_blocked = is_blocked;
        self.sync(now)
    }

    /// Call when `deadline` has passed.
    pub fn expire(&mut self, now: Instant) -> Vec<Action> {
        match self.remove_at {
            Some(time) if time <= now && self.is_plugged => {
                self.forget_device();
                vec![Action::Unplug]
            }
            // Time to try the backend again, if the pad is still wanted.
            _ => self.sync(now),
        }
    }

    /// When `expire` has something to do.
    pub fn deadline(&self) -> Option<Instant> {
        if self.is_plugged { self.remove_at } else { self.retry_at.filter(|_| self.is_active()) }
    }

    /// The backend could not plug the pad in, or lost it: nothing is plugged in, and it is tried again
    /// `RETRY_INTERVAL` later if the pad is still wanted then.
    pub fn failed(&mut self, now: Instant) {
        self.forget_device();
        self.retry_at = Some(now + RETRY_INTERVAL);
    }

    pub fn is_plugged(&self) -> bool {
        self.is_plugged
    }

    fn forget_device(&mut self) {
        self.is_plugged = false;
        self.reported = XusbReport::NEUTRAL;
        self.remove_at = None;
    }

    fn is_active(&self) -> bool {
        self.owner.is_some() && !self.is_blocked
    }

    fn sync(&mut self, now: Instant) -> Vec<Action> {
        let is_active = self.is_active();
        let mut actions = Vec::new();
        if is_active {
            self.remove_at = None;
            if !self.is_plugged && self.retry_at.is_none_or(|time| time <= now) {
                self.retry_at = None;
                self.is_plugged = true;
                self.reported = XusbReport::NEUTRAL;
                actions.extend([Action::PlugIn, Action::Report(WAKE), Action::Report(XusbReport::NEUTRAL)]);
            }
        } else if self.is_plugged && self.remove_at.is_none() {
            self.remove_at = Some(now + REMOVAL_GRACE);
        }
        let target = if is_active { self.wanted } else { XusbReport::NEUTRAL };
        if self.is_plugged && self.reported != target {
            self.reported = target;
            actions.push(Action::Report(target));
        }
        actions
    }
}

/// What the session tells its gamepad thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    /// A packet of the client for a stream that is open, and this server's clock when it came.
    Packet { packet: GamepadPacket, arrival_ns: u64 },
    /// The stream ended: a pad its window sent holds nothing any more.
    StreamClosed(u32),
    /// The pad must hold nothing (`is_blocked`: the screen is locked, the session left the console or a secure
    /// desktop is shown), or no longer.
    Blocked(bool),
    /// The connection is over.
    End,
}

/// Whether the virtual pad holds nothing in this session state: when injected keys and clicks reach no app
/// (`accepts_input`), and while a secure desktop (a User Account Control prompt, W-104) is shown, where keys and
/// clicks fail too, so that a game behind the prompt does not go on taking the pad (P3-5, 2026-12-13).
pub fn is_blocked(state: &RemoteSessionState) -> bool {
    !state.accepts_input() || state.is_secure_desktop_active == Some(true)
}

/// What makes virtual pads: the driver.
pub trait Backend {
    type Device: Device;

    /// A new pad, plugged in and ready for reports. It is unplugged when dropped.
    fn plug_in(&mut self) -> Result<Self::Device, String>;
}

/// A plugged-in virtual pad.
pub trait Device {
    fn report(&mut self, report: &XusbReport) -> Result<(), String>;
}

fn trace_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("DESKMELT_GAMEPAD_TRACE").is_some_and(|v| !v.is_empty() && v != "0"))
}

/// Runs one session's virtual pad until `Message::End` or until every sender is gone; the pad is unplugged then.
/// Every packet is carried out in order (not only the latest), so that a press and its release that come together
/// are both seen by the game; a report takes about 0.1 ms (spike S26), so nothing piles up.
pub fn serve<B: Backend>(messages: Receiver<Message>, mut backend: B, mut log: impl FnMut(&str)) {
    let trace = trace_enabled();
    let mut pad = Pad::default();
    let mut device: Option<B::Device> = None;
    let mut delays = DelayLog::default();
    let mut log_at: Option<Instant> = None;
    loop {
        let deadline = [pad.deadline(), log_at].into_iter().flatten().min();
        let message = match deadline {
            Some(deadline) => match messages.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match messages.recv() {
                Ok(message) => Some(message),
                Err(_) => break,
            },
        };
        let now = Instant::now();
        let (traced_packet, traced_arrival) = match message {
            Some(Message::Packet { packet, arrival_ns }) if trace => (Some(packet), arrival_ns),
            _ => (None, 0),
        };
        let actions = match message {
            Some(Message::Packet { packet, arrival_ns }) => {
                delays.add(&packet, arrival_ns);
                log_at.get_or_insert(now + LOG_INTERVAL);
                match packet.kind {
                    // One pad for now: a client that sends several merges them itself.
                    _ if packet.pad_index != 0 => Vec::new(),
                    GamepadPacket::KIND_STATE => pad.state(packet.stream_id, XusbReport::from_packet(&packet), now),
                    GamepadPacket::KIND_DETACH => pad.detach(packet.stream_id, now),
                    _ => Vec::new(),
                }
            }
            Some(Message::StreamClosed(stream_id)) => pad.detach(stream_id, now),
            Some(Message::Blocked(is_blocked)) => pad.set_blocked(is_blocked, now),
            Some(Message::End) => break,
            None => {
                if log_at.is_some_and(|time| time <= now) {
                    log_at = None;
                    if let Some(line) = delays.take_line() {
                        log(&line);
                    }
                }
                pad.expire(now)
            }
        };
        for action in actions {
            let op_start = trace.then(Instant::now);
            let result = match action {
                Action::PlugIn => backend.plug_in().map(|plugged| {
                    device = Some(plugged);
                    log("virtual pad plugged in");
                }),
                Action::Report(report) => {
                    let res = device.as_mut().map_or(Ok(()), |device| device.report(&report));
                    if let Some(t0) = op_start
                        && res.is_ok()
                    {
                        let dur_us = t0.elapsed().as_micros();
                        if let Some(p) = traced_packet {
                            log(&format!(
                                "trace pad stream={} seq={} sent={} arr={} kind={} rep=({},{},{},{},b={:#06x},lt={},rt={}) report_us={dur_us}",
                                p.stream_id,
                                p.sequence,
                                p.sent_at,
                                traced_arrival,
                                p.kind,
                                report.thumb_lx,
                                report.thumb_ly,
                                report.thumb_rx,
                                report.thumb_ry,
                                report.buttons,
                                report.left_trigger,
                                report.right_trigger,
                            ));
                        } else {
                            log(&format!(
                                "trace pad event rep=({},{},{},{},b={:#06x},lt={},rt={}) report_us={dur_us}",
                                report.thumb_lx,
                                report.thumb_ly,
                                report.thumb_rx,
                                report.thumb_ry,
                                report.buttons,
                                report.left_trigger,
                                report.right_trigger,
                            ));
                        }
                    }
                    res
                }
                Action::Unplug => {
                    device = None;
                    log("virtual pad unplugged");
                    Ok(())
                }
            };
            if let Err(error) = result {
                log(&format!("virtual pad failed: {error}"));
                device = None;
                pad.failed(now);
                break;
            }
        }
    }
    if device.is_some() {
        log("virtual pad unplugged: the connection ended");
    }
}

/// How late the packets came, for the log: `arrival - sentAt` of those that carry a time, and how many were missing
/// or out of order by their sequence numbers.
#[derive(Debug, Default)]
pub struct DelayLog {
    count: u32,
    timed: u32,
    sum_ns: i64,
    min_ns: i64,
    max_ns: i64,
    gaps: u32,
    last_sequence: Option<u32>,
}

impl DelayLog {
    pub fn add(&mut self, packet: &GamepadPacket, arrival_ns: u64) {
        self.count += 1;
        if let Some(last) = self.last_sequence
            && packet.sequence != last.wrapping_add(1)
            // A new connection of the same client starts at 0 again.
            && packet.sequence != 0
        {
            self.gaps += 1;
        }
        self.last_sequence = Some(packet.sequence);
        if packet.sent_at == 0 {
            return;
        }
        let delay = arrival_ns as i64 - packet.sent_at as i64;
        if self.timed == 0 {
            (self.min_ns, self.max_ns) = (delay, delay);
        }
        self.timed += 1;
        self.sum_ns += delay;
        self.min_ns = self.min_ns.min(delay);
        self.max_ns = self.max_ns.max(delay);
    }

    /// One line about the packets since the last call, or nothing when none came. The delay includes the error of
    /// the client's estimate of this server's clock, so it can be a little below zero.
    pub fn take_line(&mut self) -> Option<String> {
        if self.count == 0 {
            return None;
        }
        let ms = |ns: i64| ns as f64 / 1e6;
        let delay = if self.timed == 0 {
            "no times".to_owned()
        } else {
            format!(
                "delay {:.1} / {:.1} / {:.1} ms (min / mean / max of {})",
                ms(self.min_ns),
                ms(self.sum_ns / i64::from(self.timed)),
                ms(self.max_ns),
                self.timed
            )
        };
        let line = format!("{} packets, {delay}, {} out of sequence", self.count, self.gaps);
        *self = Self { last_sequence: self.last_sequence, ..Self::default() };
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_pad_is_blocked_whenever_input_cannot_reach_an_app() {
        let open = RemoteSessionState {
            is_screen_locked: false,
            is_on_console: true,
            is_secure_input_active: None,
            is_secure_desktop_active: None,
            system_dialog: None,
            is_elevated_input_allowed: None,
        };
        assert!(!super::is_blocked(&open));
        assert!(!super::is_blocked(&RemoteSessionState { is_secure_desktop_active: Some(false), ..open.clone() }));
        assert!(super::is_blocked(&RemoteSessionState { is_secure_desktop_active: Some(true), ..open.clone() }));
        assert!(super::is_blocked(&RemoteSessionState { is_screen_locked: true, ..open.clone() }));
        assert!(super::is_blocked(&RemoteSessionState { is_on_console: false, ..open.clone() }));
    }

    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};

    use super::*;

    fn report(buttons: u16) -> XusbReport {
        XusbReport { buttons, ..XusbReport::NEUTRAL }
    }

    #[test]
    fn xinput_buttons_become_wire_buttons() {
        assert_eq!(wire_buttons_from_xinput(xusb::A), buttons::A);
        assert_eq!(wire_buttons_from_xinput(xusb::DPAD_LEFT), buttons::DPAD_LEFT);
        assert_eq!(wire_buttons_from_xinput(xusb::LEFT_SHOULDER | xusb::A), buttons::LEFT_SHOULDER | buttons::A);
        assert_eq!(wire_buttons_from_xinput(0), 0);
        for (bit, button) in BUTTONS {
            assert_eq!(wire_buttons_from_xinput(button), bit);
            let packet = GamepadPacket { buttons: wire_buttons_from_xinput(button), ..Default::default() };
            assert_eq!(XusbReport::from_packet(&packet).buttons, button, "the round trip of {button:#06x}");
        }
    }

    #[test]
    fn a_packet_becomes_an_xbox_360_report() {
        let packet = GamepadPacket {
            buttons: buttons::A | buttons::Y | buttons::GUIDE | buttons::DPAD_LEFT | buttons::RIGHT_STICK | 1 << 20,
            left_trigger: 65535,
            right_trigger: 32768,
            left_stick_x: -32767,
            left_stick_y: 32767,
            right_stick_x: 1,
            right_stick_y: -1,
            ..GamepadPacket::default()
        };
        assert_eq!(
            XusbReport::from_packet(&packet),
            XusbReport {
                buttons: xusb::A | xusb::Y | xusb::GUIDE | xusb::DPAD_LEFT | xusb::RIGHT_THUMB,
                left_trigger: 255,
                right_trigger: 128,
                thumb_lx: -32767,
                thumb_ly: 32767,
                thumb_rx: 1,
                thumb_ry: -1,
            }
        );
        assert_eq!(XusbReport::from_packet(&GamepadPacket::default()), XusbReport::NEUTRAL);
    }

    #[test]
    fn every_button_has_its_own_bit() {
        let all = BUTTONS.iter().fold(0u16, |all, (_, button)| {
            assert_eq!(all & button, 0);
            all | button
        });
        assert_eq!(all, 0xF7FF);
        for (bit, button) in BUTTONS {
            let packet = GamepadPacket { buttons: bit, ..GamepadPacket::default() };
            assert_eq!(XusbReport::from_packet(&packet).buttons, button);
        }
    }

    #[test]
    fn triggers_keep_their_ends() {
        assert_eq!(trigger(0), 0);
        assert_eq!(trigger(128), 0);
        assert_eq!(trigger(129), 1);
        assert_eq!(trigger(65535 - 129), 254);
        assert_eq!(trigger(65535 - 128), 255);
        assert_eq!(trigger(65535), 255);
    }

    #[test]
    fn the_first_state_plugs_the_pad_in_and_clears_what_xinput_remembers() {
        let now = Instant::now();
        let mut pad = Pad::default();
        assert_eq!(
            pad.state(7, report(xusb::A), now),
            [Action::PlugIn, Action::Report(WAKE), Action::Report(XusbReport::NEUTRAL), Action::Report(report(xusb::A))]
        );
        assert!(pad.is_plugged());
        // The same again is nothing new; a change is one report.
        assert_eq!(pad.state(7, report(xusb::A), now), []);
        assert_eq!(pad.state(7, report(xusb::B), now), [Action::Report(report(xusb::B))]);
        assert_eq!(pad.deadline(), None);
    }

    #[test]
    fn a_neutral_first_state_still_plugs_the_pad_in() {
        let mut pad = Pad::default();
        assert_eq!(
            pad.state(7, XusbReport::NEUTRAL, Instant::now()),
            [Action::PlugIn, Action::Report(WAKE), Action::Report(XusbReport::NEUTRAL)]
        );
    }

    #[test]
    fn detaching_lets_go_at_once_and_unplugs_after_the_grace() {
        let now = Instant::now();
        let mut pad = Pad::default();
        pad.state(7, report(xusb::A), now);
        // Another window's detach is not this pad's.
        assert_eq!(pad.detach(8, now), []);
        assert_eq!(pad.detach(7, now), [Action::Report(XusbReport::NEUTRAL)]);
        assert_eq!(pad.deadline(), Some(now + REMOVAL_GRACE));
        assert_eq!(pad.detach(7, now), []);
        assert_eq!(pad.expire(now + REMOVAL_GRACE - Duration::from_millis(1)), []);
        assert_eq!(pad.expire(now + REMOVAL_GRACE), [Action::Unplug]);
        assert!(!pad.is_plugged());
        assert_eq!(pad.deadline(), None);
        assert_eq!(pad.expire(now + REMOVAL_GRACE * 2), []);
        // The next state starts over.
        assert_eq!(pad.state(7, XusbReport::NEUTRAL, now).first(), Some(&Action::PlugIn));
    }

    #[test]
    fn a_state_within_the_grace_keeps_the_pad() {
        let now = Instant::now();
        let mut pad = Pad::default();
        pad.state(7, report(xusb::A), now);
        pad.detach(7, now);
        // Another window of the client takes the pad over.
        assert_eq!(pad.state(8, report(xusb::X), now + Duration::from_secs(5)), [Action::Report(report(xusb::X))]);
        assert_eq!(pad.deadline(), None);
        assert_eq!(pad.expire(now + REMOVAL_GRACE * 2), []);
        // And the old window's late detach does not take it away.
        assert_eq!(pad.detach(7, now), []);
    }

    #[test]
    fn a_locked_screen_gets_nothing_and_the_pad_comes_back_as_the_client_holds_it() {
        let now = Instant::now();
        let mut pad = Pad::default();
        pad.state(7, report(xusb::A), now);
        assert_eq!(pad.set_blocked(true, now), [Action::Report(XusbReport::NEUTRAL)]);
        assert_eq!(pad.deadline(), Some(now + REMOVAL_GRACE));
        assert_eq!(pad.state(7, report(xusb::B), now), []);
        assert_eq!(pad.set_blocked(false, now), [Action::Report(report(xusb::B))]);
        assert_eq!(pad.deadline(), None);
        // Locked for longer than the grace: unplugged, and plugged in again after unlocking.
        pad.set_blocked(true, now);
        assert_eq!(pad.expire(now + REMOVAL_GRACE), [Action::Unplug]);
        assert_eq!(pad.state(7, report(xusb::B), now + REMOVAL_GRACE), []);
        assert_eq!(
            pad.set_blocked(false, now + REMOVAL_GRACE),
            [Action::PlugIn, Action::Report(WAKE), Action::Report(XusbReport::NEUTRAL), Action::Report(report(xusb::B))]
        );
        // Nothing is plugged in for a client that never sent a pad.
        let mut idle = Pad::default();
        assert_eq!(idle.set_blocked(true, now), []);
        assert_eq!(idle.set_blocked(false, now), []);
    }

    #[test]
    fn a_pad_that_could_not_be_plugged_in_is_tried_again_with_the_next_state() {
        let now = Instant::now();
        let mut pad = Pad::default();
        pad.state(7, report(xusb::A), now);
        pad.failed(now);
        assert!(!pad.is_plugged());
        // Not for every packet: once the interval has passed, with a packet or without one.
        assert_eq!(pad.state(7, report(xusb::B), now + Duration::from_secs(1)), []);
        assert_eq!(pad.deadline(), Some(now + RETRY_INTERVAL));
        assert_eq!(
            pad.expire(now + RETRY_INTERVAL),
            [Action::PlugIn, Action::Report(WAKE), Action::Report(XusbReport::NEUTRAL), Action::Report(report(xusb::B))]
        );
        assert_eq!(pad.deadline(), None);
        // A pad nobody sends any more is not tried again.
        pad.failed(now);
        pad.detach(7, now);
        assert_eq!(pad.deadline(), None);
        assert_eq!(pad.expire(now + RETRY_INTERVAL), []);
        assert_eq!(pad.state(7, report(xusb::A), now + RETRY_INTERVAL).first(), Some(&Action::PlugIn));
    }

    /// What a backend was asked to do, in order.
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Done {
        PlugIn,
        Report(XusbReport),
        Unplug,
    }

    struct Recorder {
        done: Arc<Mutex<Vec<Done>>>,
        /// How many of the next plug-ins fail.
        failures: u32,
    }

    struct RecordedDevice(Arc<Mutex<Vec<Done>>>);

    impl Backend for Recorder {
        type Device = RecordedDevice;

        fn plug_in(&mut self) -> Result<RecordedDevice, String> {
            if self.failures > 0 {
                self.failures -= 1;
                return Err("no driver".into());
            }
            self.done.lock().unwrap().push(Done::PlugIn);
            Ok(RecordedDevice(self.done.clone()))
        }
    }

    impl Device for RecordedDevice {
        fn report(&mut self, report: &XusbReport) -> Result<(), String> {
            self.0.lock().unwrap().push(Done::Report(*report));
            Ok(())
        }
    }

    impl Drop for RecordedDevice {
        fn drop(&mut self) {
            self.0.lock().unwrap().push(Done::Unplug);
        }
    }

    /// Runs `serve` over the messages and returns what the backend did and what was logged.
    fn served(messages: &[Message], failures: u32) -> (Vec<Done>, Vec<String>) {
        let done = Arc::new(Mutex::new(Vec::new()));
        let (sender, receiver) = mpsc::channel();
        for message in messages {
            sender.send(*message).unwrap();
        }
        drop(sender);
        let mut lines = Vec::new();
        serve(receiver, Recorder { done: done.clone(), failures }, |line| lines.push(line.to_owned()));
        let done = done.lock().unwrap().clone();
        (done, lines)
    }

    fn state(stream_id: u32, buttons: u32) -> Message {
        Message::Packet { packet: GamepadPacket { stream_id, buttons, ..GamepadPacket::default() }, arrival_ns: 0 }
    }

    #[test]
    fn serving_carries_out_every_packet_and_unplugs_at_the_end() {
        let detach = GamepadPacket { kind: GamepadPacket::KIND_DETACH, stream_id: 7, ..GamepadPacket::default() };
        let other_pad = GamepadPacket { pad_index: 1, stream_id: 7, buttons: buttons::Y, ..GamepadPacket::default() };
        let unknown = GamepadPacket { kind: 9, stream_id: 7, buttons: buttons::Y, ..GamepadPacket::default() };
        let (done, lines) = served(
            &[
                // A press and its release in one read of the socket: both reach the pad.
                state(7, buttons::A),
                state(7, 0),
                state(7, buttons::B),
                Message::Packet { packet: other_pad, arrival_ns: 0 },
                Message::Packet { packet: unknown, arrival_ns: 0 },
                Message::Blocked(true),
                Message::Blocked(false),
                Message::StreamClosed(8),
                Message::Packet { packet: detach, arrival_ns: 0 },
                state(7, buttons::X),
            ],
            0,
        );
        assert_eq!(
            done,
            [
                Done::PlugIn,
                Done::Report(WAKE),
                Done::Report(XusbReport::NEUTRAL),
                Done::Report(report(xusb::A)),
                Done::Report(XusbReport::NEUTRAL),
                Done::Report(report(xusb::B)),
                Done::Report(XusbReport::NEUTRAL),
                Done::Report(report(xusb::B)),
                Done::Report(XusbReport::NEUTRAL),
                Done::Report(report(xusb::X)),
                Done::Unplug,
            ]
        );
        assert_eq!(lines, ["virtual pad plugged in", "virtual pad unplugged: the connection ended"]);
    }

    #[test]
    fn serving_stops_at_the_end_message_although_a_sender_is_left() {
        let done = Arc::new(Mutex::new(Vec::new()));
        let (sender, receiver) = mpsc::channel();
        sender.send(state(7, buttons::A)).unwrap();
        sender.send(Message::End).unwrap();
        sender.send(state(7, buttons::B)).unwrap();
        serve(receiver, Recorder { done: done.clone(), failures: 0 }, |_| {});
        assert_eq!(done.lock().unwrap().last(), Some(&Done::Unplug));
        assert!(!done.lock().unwrap().contains(&Done::Report(report(xusb::B))));
        drop(sender);
    }

    #[test]
    fn serving_without_a_driver_plugs_nothing_in_and_says_so_once() {
        let (done, lines) = served(&[state(7, buttons::A), state(7, 0), state(7, buttons::B)], 1);
        assert_eq!(done, []);
        assert_eq!(lines, ["virtual pad failed: no driver"]);
    }

    #[test]
    fn the_log_line_tells_the_delay_and_what_was_missing() {
        let mut log = DelayLog::default();
        assert_eq!(log.take_line(), None);
        let packet = |sequence, sent_at| GamepadPacket { sequence, sent_at, ..GamepadPacket::default() };
        log.add(&packet(0, 0), 5_000_000);
        log.add(&packet(1, 1_000_000), 3_000_000);
        log.add(&packet(2, 2_000_000), 8_000_000);
        log.add(&packet(4, 9_000_000), 8_500_000);
        assert_eq!(
            log.take_line().unwrap(),
            "4 packets, delay -0.5 / 2.5 / 6.0 ms (min / mean / max of 3), 1 out of sequence"
        );
        assert_eq!(log.take_line(), None);
        // The sequence carries on over lines, and a connection that starts over is not a gap.
        log.add(&packet(5, 0), 0);
        log.add(&packet(0, 0), 0);
        assert_eq!(log.take_line().unwrap(), "2 packets, no times, 0 out of sequence");
    }
}
