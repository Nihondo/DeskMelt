//! `DMClient/GamepadChannel.swift`: when to send a pad's state to a server that reproduces it with a virtual controller
//! (protocol 19, `GamepadPacket`), without the clock, the timer or the socket: the caller passes the time and does what
//! [`Outcome`] says, so that it can be tested here and shared by the Android client.
//!
//! A change of the buttons is sent at once. While only sticks and triggers move, at most one packet per
//! [`ANALOG_INTERVAL_NANOS`] goes out, with the latest values: [`Outcome::WakeAfter`] says when to call
//! [`GamepadChannel::flush`]. A pad that no longer goes to a window is [`detached`](GamepadChannel::detach), and the
//! server lets go of everything.

use dm_protocol::GamepadPacket;

/// The shortest time between two packets that differ only in sticks and triggers (250 a second).
pub const ANALOG_INTERVAL_NANOS: u64 = 4_000_000;

/// What a pad holds, in the units of `GamepadPacket`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GamepadValues {
    /// Bits of `dm_protocol::gamepad::buttons`.
    pub buttons: u32,
    /// 0…65535.
    pub left_trigger: u16,
    pub right_trigger: u16,
    /// -32767…32767, right and up positive.
    pub left_stick_x: i16,
    pub left_stick_y: i16,
    pub right_stick_x: i16,
    pub right_stick_y: i16,
}

/// What the caller has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    /// Send this packet.
    Send(GamepadPacket),
    /// The latest values are held back: call `flush` after this many nanoseconds.
    WakeAfter(u64),
}

#[derive(Debug, Default)]
pub struct GamepadChannel {
    sequence: u32,
    /// What the server knows: the stream and the values of the last packet (`None`: no pad is being sent).
    last_sent: Option<(u32, GamepadValues)>,
    last_send_time: u64,
    /// Values held back by the analog interval.
    pending: Option<(u32, GamepadValues)>,
    /// The server's clock minus this device's, for `GamepadPacket::sent_at`.
    clock_offset: Option<i64>,
}

impl GamepadChannel {
    pub fn new() -> Self {
        Self::default()
    }

    /// A new connection: the server knows of no pad, and the numbers start over.
    pub fn reset(&mut self) {
        *self = Self { clock_offset: self.clock_offset, ..Self::default() };
    }

    pub fn set_clock_offset(&mut self, offset: Option<i64>) {
        self.clock_offset = offset;
    }

    /// The pad holds `values` now, for the window of `stream_id`; `now` is the device's clock in nanoseconds.
    pub fn send(&mut self, values: GamepadValues, stream_id: u32, now: u64) -> Outcome {
        if let Some((last_stream, last)) = self.last_sent
            && last_stream == stream_id
        {
            if last == values {
                self.pending = None;
                return Outcome::Nothing;
            }
            let due = self.last_send_time.saturating_add(ANALOG_INTERVAL_NANOS);
            if last.buttons == values.buttons && now < due {
                self.pending = Some((stream_id, values));
                return Outcome::WakeAfter(due - now);
            }
        }
        Outcome::Send(self.emit(GamepadPacket::KIND_STATE, stream_id, values, now))
    }

    /// The timer `WakeAfter` asked for has run: sends the held back values if the interval is over.
    pub fn flush(&mut self, now: u64) -> Outcome {
        let Some((stream_id, values)) = self.pending else { return Outcome::Nothing };
        // A button or a new window may have sent since the timer was set.
        let due = self.last_send_time.saturating_add(ANALOG_INTERVAL_NANOS);
        if now < due {
            return Outcome::WakeAfter(due - now);
        }
        Outcome::Send(self.emit(GamepadPacket::KIND_STATE, stream_id, values, now))
    }

    /// The pad no longer goes to the window of `stream_id`. Nothing is sent if the server was not told of a pad there.
    pub fn detach(&mut self, stream_id: u32, now: u64) -> Option<GamepadPacket> {
        if self.last_sent.is_none_or(|(last_stream, _)| last_stream != stream_id) {
            return None;
        }
        let packet = self.emit(GamepadPacket::KIND_DETACH, stream_id, GamepadValues::default(), now);
        self.last_sent = None;
        Some(packet)
    }

    fn emit(&mut self, kind: u8, stream_id: u32, values: GamepadValues, now: u64) -> GamepadPacket {
        self.pending = None;
        self.last_sent = Some((stream_id, values));
        self.last_send_time = now;
        let sent_at = self.clock_offset.map_or(0, |offset| (now as i64).saturating_add(offset).max(0) as u64);
        let packet = GamepadPacket {
            kind,
            pad_index: 0,
            flags: 0,
            stream_id,
            sequence: self.sequence,
            sent_at,
            buttons: values.buttons,
            left_trigger: values.left_trigger,
            right_trigger: values.right_trigger,
            left_stick_x: values.left_stick_x,
            left_stick_y: values.left_stick_y,
            right_stick_x: values.right_stick_x,
            right_stick_y: values.right_stick_y,
        };
        self.sequence = self.sequence.wrapping_add(1);
        packet
    }
}

#[cfg(test)]
mod tests {
    use dm_protocol::gamepad::buttons;

    use super::*;

    const MS: u64 = 1_000_000;

    fn pressed(buttons: u32) -> GamepadValues {
        GamepadValues { buttons, ..Default::default() }
    }

    fn stick(x: i16) -> GamepadValues {
        GamepadValues { left_stick_x: x, ..Default::default() }
    }

    fn sent(outcome: Outcome) -> GamepadPacket {
        match outcome {
            Outcome::Send(packet) => packet,
            other => panic!("expected a packet, got {other:?}"),
        }
    }

    #[test]
    fn the_first_state_is_sent_at_once_and_a_repeat_is_not() {
        let mut channel = GamepadChannel::new();
        let first = sent(channel.send(pressed(buttons::A), 7, 100 * MS));
        assert_eq!((first.kind, first.stream_id, first.sequence, first.buttons), (GamepadPacket::KIND_STATE, 7, 0, buttons::A));
        assert_eq!(channel.send(pressed(buttons::A), 7, 200 * MS), Outcome::Nothing);
    }

    #[test]
    fn a_change_of_the_buttons_is_sent_at_once_even_inside_the_analog_interval() {
        let mut channel = GamepadChannel::new();
        sent(channel.send(pressed(0), 1, 100 * MS));
        let packet = sent(channel.send(pressed(buttons::B), 1, 100 * MS + 1));
        assert_eq!((packet.sequence, packet.buttons), (1, buttons::B));
    }

    #[test]
    fn stick_movement_within_the_interval_is_held_back_and_the_latest_value_goes_later() {
        let mut channel = GamepadChannel::new();
        sent(channel.send(stick(0), 1, 100 * MS));
        assert_eq!(channel.send(stick(100), 1, 100 * MS + MS), Outcome::WakeAfter(3 * MS));
        assert_eq!(channel.send(stick(200), 1, 100 * MS + 2 * MS), Outcome::WakeAfter(2 * MS));
        // Too early: asked to wait again.
        assert_eq!(channel.flush(100 * MS + 3 * MS), Outcome::WakeAfter(MS));
        let packet = sent(channel.flush(100 * MS + 4 * MS));
        assert_eq!(packet.left_stick_x, 200, "the latest value, not the first held back");
        assert_eq!(channel.flush(100 * MS + 9 * MS), Outcome::Nothing, "nothing is pending any more");
    }

    #[test]
    fn stick_movement_after_the_interval_is_sent_directly() {
        let mut channel = GamepadChannel::new();
        sent(channel.send(stick(0), 1, 0));
        let packet = sent(channel.send(stick(50), 1, ANALOG_INTERVAL_NANOS));
        assert_eq!(packet.left_stick_x, 50);
    }

    #[test]
    fn going_back_to_what_the_server_has_cancels_what_was_held_back() {
        let mut channel = GamepadChannel::new();
        sent(channel.send(stick(0), 1, 0));
        assert!(matches!(channel.send(stick(300), 1, MS), Outcome::WakeAfter(_)));
        assert_eq!(channel.send(stick(0), 1, 2 * MS), Outcome::Nothing);
        assert_eq!(channel.flush(10 * MS), Outcome::Nothing);
    }

    #[test]
    fn a_new_window_gets_the_state_at_once() {
        let mut channel = GamepadChannel::new();
        sent(channel.send(stick(10), 1, 0));
        let packet = sent(channel.send(stick(20), 2, MS));
        assert_eq!((packet.stream_id, packet.left_stick_x), (2, 20));
    }

    #[test]
    fn detach_is_sent_once_for_the_window_that_had_the_pad() {
        let mut channel = GamepadChannel::new();
        assert_eq!(channel.detach(1, 0), None, "no pad was sent");
        sent(channel.send(pressed(buttons::A), 1, 0));
        assert_eq!(channel.detach(2, MS), None, "another window");
        let packet = channel.detach(1, 2 * MS).expect("detach");
        assert_eq!((packet.kind, packet.stream_id, packet.buttons), (GamepadPacket::KIND_DETACH, 1, 0));
        assert_eq!(channel.detach(1, 3 * MS), None, "only once");
        // Held again afterwards: the next state is a fresh one.
        assert_eq!(sent(channel.send(pressed(buttons::A), 1, 4 * MS)).kind, GamepadPacket::KIND_STATE);
    }

    #[test]
    fn sent_at_is_the_servers_clock_when_the_offset_is_known() {
        let mut channel = GamepadChannel::new();
        assert_eq!(sent(channel.send(pressed(1), 1, 1_000)).sent_at, 0, "unknown offset");
        channel.set_clock_offset(Some(5_000));
        assert_eq!(sent(channel.send(pressed(2), 1, 2_000)).sent_at, 7_000);
        channel.set_clock_offset(Some(-10_000));
        assert_eq!(sent(channel.send(pressed(3), 1, 3_000)).sent_at, 0, "never negative");
    }

    #[test]
    fn reset_starts_the_numbers_over_and_forgets_the_pad() {
        let mut channel = GamepadChannel::new();
        sent(channel.send(pressed(1), 1, 0));
        sent(channel.send(pressed(2), 1, MS));
        channel.reset();
        let packet = sent(channel.send(pressed(2), 1, 2 * MS));
        assert_eq!(packet.sequence, 0, "a new connection counts from 0, and the same values are sent again");
    }
}
