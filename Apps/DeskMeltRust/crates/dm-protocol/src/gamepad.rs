//! `DMProtocol/GamepadPacket.swift` (protocol 19): what a game controller holds, for the server to reproduce with a
//! virtual controller. Sent only to servers that advertise `ServerCapability::VirtualGamepad`.

use crate::frame::{FrameError, Reader, Writer};

/// `kind u8 | padIndex u8 | flags u16 | streamID u32 | sequence u32 | sentAt u64 | buttons u32 | leftTrigger u16 |
/// rightTrigger u16 | leftStickX i16 | leftStickY i16 | rightStickX i16 | rightStickY i16`, big endian. Bytes after
/// these are ignored, and `kind` stays a number so that a kind this side does not know still decodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GamepadPacket {
    /// `KIND_STATE`, `KIND_DETACH`, `KIND_RUMBLE` or something newer.
    pub kind: u8,
    /// Which of the client's pads; always 0 for now.
    pub pad_index: u8,
    /// Reserved, 0.
    pub flags: u16,
    /// The stream whose window has the input.
    pub stream_id: u32,
    /// Counts up per connection.
    pub sequence: u32,
    /// When the client sent it in this server's clock as the client estimates it (nanoseconds), or 0 when unknown.
    pub sent_at: u64,
    /// Bits of `buttons::*`.
    pub buttons: u32,
    /// 0…65535.
    pub left_trigger: u16,
    pub right_trigger: u16,
    /// -32767…32767, right and up positive (as XInput has them).
    pub left_stick_x: i16,
    pub left_stick_y: i16,
    pub right_stick_x: i16,
    pub right_stick_y: i16,
}

impl GamepadPacket {
    /// The pad holds these values now.
    pub const KIND_STATE: u8 = 0;
    /// The pad is no longer sent: let go of everything; the virtual controller may be removed.
    pub const KIND_DETACH: u8 = 1;
    /// Reserved for vibration, from the server to the client.
    pub const KIND_RUMBLE: u8 = 2;

    pub const ENCODED_SIZE: usize = 36;

    pub(crate) fn encode_into(&self, writer: &mut Writer) {
        writer.u8(self.kind);
        writer.u8(self.pad_index);
        writer.u16(self.flags);
        writer.u32(self.stream_id);
        writer.u32(self.sequence);
        writer.u64(self.sent_at);
        writer.u32(self.buttons);
        writer.u16(self.left_trigger);
        writer.u16(self.right_trigger);
        writer.u16(self.left_stick_x as u16);
        writer.u16(self.left_stick_y as u16);
        writer.u16(self.right_stick_x as u16);
        writer.u16(self.right_stick_y as u16);
    }

    pub(crate) fn decode(payload: &[u8]) -> Result<Self, FrameError> {
        let mut reader = Reader::new(payload);
        Ok(Self {
            kind: reader.u8()?,
            pad_index: reader.u8()?,
            flags: reader.u16()?,
            stream_id: reader.u32()?,
            sequence: reader.u32()?,
            sent_at: reader.u64()?,
            buttons: reader.u32()?,
            left_trigger: reader.u16()?,
            right_trigger: reader.u16()?,
            left_stick_x: reader.u16()? as i16,
            left_stick_y: reader.u16()? as i16,
            right_stick_x: reader.u16()? as i16,
            right_stick_y: reader.u16()? as i16,
        })
    }
}

/// `GamepadButtons` (DMInput): the bits of `GamepadPacket::buttons`. The triggers are not among them.
pub mod buttons {
    pub const A: u32 = 1 << 0;
    pub const B: u32 = 1 << 1;
    pub const X: u32 = 1 << 2;
    pub const Y: u32 = 1 << 3;
    pub const LEFT_SHOULDER: u32 = 1 << 4;
    pub const RIGHT_SHOULDER: u32 = 1 << 5;
    pub const BACK: u32 = 1 << 6;
    pub const START: u32 = 1 << 7;
    pub const GUIDE: u32 = 1 << 8;
    pub const LEFT_STICK: u32 = 1 << 9;
    pub const RIGHT_STICK: u32 = 1 << 10;
    pub const DPAD_UP: u32 = 1 << 11;
    pub const DPAD_DOWN: u32 = 1 << 12;
    pub const DPAD_LEFT: u32 = 1 << 13;
    pub const DPAD_RIGHT: u32 = 1 << 14;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{HEADER_SIZE, WireMessage, decode, encode, parse_header};

    fn packet() -> GamepadPacket {
        GamepadPacket {
            kind: GamepadPacket::KIND_STATE,
            stream_id: 7,
            sequence: 3,
            sent_at: 1_000,
            buttons: buttons::A | buttons::DPAD_LEFT,
            left_trigger: 65535,
            left_stick_x: -32767,
            right_stick_y: 12_345,
            ..GamepadPacket::default()
        }
    }

    #[test]
    fn round_trips_in_its_fixed_length() {
        let frame = encode(&WireMessage::Gamepad(packet())).unwrap();
        assert_eq!(frame.len(), HEADER_SIZE + GamepadPacket::ENCODED_SIZE);
        let (kind, length) = parse_header(&frame[..HEADER_SIZE]).unwrap();
        assert_eq!(length, GamepadPacket::ENCODED_SIZE);
        assert_eq!(decode(kind, &frame[HEADER_SIZE..]).unwrap(), WireMessage::Gamepad(packet()));
    }

    #[test]
    fn ignores_what_a_newer_sender_appends_and_keeps_an_unknown_kind() {
        let mut writer = Writer::default();
        GamepadPacket { kind: 200, ..packet() }.encode_into(&mut writer);
        writer.bytes(&[1, 2, 3]);
        assert_eq!(GamepadPacket::decode(&writer.data).unwrap(), GamepadPacket { kind: 200, ..packet() });
    }

    #[test]
    fn rejects_a_short_packet() {
        let mut writer = Writer::default();
        packet().encode_into(&mut writer);
        assert!(matches!(
            GamepadPacket::decode(&writer.data[..GamepadPacket::ENCODED_SIZE - 1]),
            Err(FrameError::Truncated)
        ));
    }
}
