//! `DMProtocol/FrameCodec.swift`: `payload length u32 | kind u8 | payload`, big-endian.

use std::fmt;

use crate::control::ControlMessage;
use crate::files::FilePacket;
use crate::gamepad::GamepadPacket;
use crate::packets::{AudioPacket, VideoPacket};

pub const HEADER_SIZE: usize = 5;
pub const MAX_PAYLOAD_SIZE: usize = 32 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Control = 1,
    Video = 2,
    Audio = 3,
    File = 4,
    Gamepad = 5,
}

impl Kind {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Control),
            2 => Some(Self::Video),
            3 => Some(Self::Audio),
            4 => Some(Self::File),
            5 => Some(Self::Gamepad),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum WireMessage {
    Control(ControlMessage),
    Video(VideoPacket),
    Audio(AudioPacket),
    File(FilePacket),
    Gamepad(GamepadPacket),
}

#[derive(Debug)]
pub enum FrameError {
    UnknownKind(u8),
    PayloadTooLarge(usize),
    Truncated,
    InvalidCodec(u8),
    /// The control message is not valid JSON or names a case this side does not know.
    Json(serde_json::Error),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownKind(kind) => write!(f, "unknown frame kind {kind}"),
            Self::PayloadTooLarge(length) => write!(f, "payload of {length} bytes is too large"),
            Self::Truncated => write!(f, "truncated packet"),
            Self::InvalidCodec(codec) => write!(f, "invalid codec {codec}"),
            Self::Json(error) => write!(f, "invalid control message: {error}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// The whole frame, header included.
pub fn encode(message: &WireMessage) -> Result<Vec<u8>, FrameError> {
    let mut writer = Writer::default();
    writer.bytes(&[0; HEADER_SIZE]);
    let kind = match message {
        WireMessage::Control(control) => {
            serde_json::to_writer(&mut writer.data, control).map_err(FrameError::Json)?;
            Kind::Control
        }
        WireMessage::Video(packet) => {
            packet.encode_into(&mut writer);
            Kind::Video
        }
        WireMessage::Audio(packet) => {
            packet.encode_into(&mut writer);
            Kind::Audio
        }
        WireMessage::File(packet) => {
            packet.encode_into(&mut writer);
            Kind::File
        }
        WireMessage::Gamepad(packet) => {
            packet.encode_into(&mut writer);
            Kind::Gamepad
        }
    };
    let length = writer.data.len() - HEADER_SIZE;
    if length > MAX_PAYLOAD_SIZE {
        return Err(FrameError::PayloadTooLarge(length));
    }
    writer.data[..4].copy_from_slice(&(length as u32).to_be_bytes());
    writer.data[4] = kind as u8;
    Ok(writer.data)
}

/// Kind and payload length from the first `HEADER_SIZE` bytes.
pub fn parse_header(header: &[u8]) -> Result<(Kind, usize), FrameError> {
    let mut reader = Reader::new(header);
    let length = reader.u32()? as usize;
    let kind_value = reader.u8()?;
    let kind = Kind::from_u8(kind_value).ok_or(FrameError::UnknownKind(kind_value))?;
    if length > MAX_PAYLOAD_SIZE {
        return Err(FrameError::PayloadTooLarge(length));
    }
    Ok((kind, length))
}

pub fn decode(kind: Kind, payload: &[u8]) -> Result<WireMessage, FrameError> {
    Ok(match kind {
        Kind::Control => WireMessage::Control(serde_json::from_slice(payload).map_err(FrameError::Json)?),
        Kind::Video => WireMessage::Video(VideoPacket::decode(payload)?),
        Kind::Audio => WireMessage::Audio(AudioPacket::decode(payload)?),
        Kind::File => WireMessage::File(FilePacket::decode(payload)?),
        Kind::Gamepad => WireMessage::Gamepad(GamepadPacket::decode(payload)?),
    })
}

#[derive(Default)]
pub(crate) struct Writer {
    pub(crate) data: Vec<u8>,
}

impl Writer {
    pub(crate) fn u8(&mut self, value: u8) {
        self.data.push(value);
    }

    pub(crate) fn u16(&mut self, value: u16) {
        self.data.extend_from_slice(&value.to_be_bytes());
    }

    pub(crate) fn u32(&mut self, value: u32) {
        self.data.extend_from_slice(&value.to_be_bytes());
    }

    pub(crate) fn u64(&mut self, value: u64) {
        self.data.extend_from_slice(&value.to_be_bytes());
    }

    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        self.data.extend_from_slice(bytes);
    }
}

pub(crate) struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    pub(crate) fn bytes(&mut self, count: usize) -> Result<&'a [u8], FrameError> {
        if self.data.len() < count {
            return Err(FrameError::Truncated);
        }
        let (head, tail) = self.data.split_at(count);
        self.data = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], FrameError> {
        Ok(self.bytes(N)?.try_into().expect("length checked"))
    }

    pub(crate) fn u8(&mut self) -> Result<u8, FrameError> {
        Ok(self.array::<1>()?[0])
    }

    pub(crate) fn u16(&mut self) -> Result<u16, FrameError> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub(crate) fn u32(&mut self) -> Result<u32, FrameError> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    pub(crate) fn u64(&mut self) -> Result<u64, FrameError> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    pub(crate) fn remaining(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packets::VideoCodec;

    fn packet(parameter_sets: Vec<Vec<u8>>) -> VideoPacket {
        VideoPacket {
            stream_id: 1,
            frame_sequence: 1,
            capture_time: 1,
            codec: VideoCodec::Hevc,
            is_key_frame: true,
            nal_unit_header_length: 4,
            parameter_sets,
            data: Vec::new(),
        }
    }

    #[test]
    fn rejects_unknown_kind() {
        assert!(matches!(parse_header(&[0, 0, 0, 1, 9]), Err(FrameError::UnknownKind(9))));
    }

    #[test]
    fn rejects_oversized_payload() {
        assert!(matches!(
            parse_header(&[0xFF, 0xFF, 0xFF, 0xFF, 1]),
            Err(FrameError::PayloadTooLarge(length)) if length == u32::MAX as usize
        ));
    }

    #[test]
    fn rejects_truncated_video_packet() {
        let frame = encode(&WireMessage::Video(packet(vec![vec![1; 10]]))).unwrap();
        assert!(matches!(decode(Kind::Video, &frame[HEADER_SIZE..HEADER_SIZE + 25]), Err(FrameError::Truncated)));
    }

    #[test]
    fn rejects_unknown_codec() {
        let mut frame = encode(&WireMessage::Video(packet(Vec::new()))).unwrap();
        frame[HEADER_SIZE + 16] = 0x7F;
        assert!(matches!(decode(Kind::Video, &frame[HEADER_SIZE..]), Err(FrameError::InvalidCodec(0x7F))));
    }

    #[test]
    fn rejects_unknown_control_case() {
        assert!(matches!(decode(Kind::Control, br#"{"somethingNew":{}}"#), Err(FrameError::Json(_))));
    }
}
