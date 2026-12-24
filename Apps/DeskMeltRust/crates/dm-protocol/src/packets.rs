//! `DMProtocol/VideoPacket.swift`, `AudioPacket.swift` and their codecs.

use serde::{Deserialize, Serialize};

use crate::frame::{FrameError, Reader, Writer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoCodec {
    Hevc,
    H264,
}

impl VideoCodec {
    pub const ALL: [Self; 2] = [Self::Hevc, Self::H264];

    pub const fn wire_value(self) -> u8 {
        match self {
            Self::Hevc => 1,
            Self::H264 => 2,
        }
    }

    pub fn from_wire_value(value: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|codec| codec.wire_value() == value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioCodecKind {
    Opus,
    Pcm16,
}

impl AudioCodecKind {
    pub const ALL: [Self; 2] = [Self::Opus, Self::Pcm16];

    pub const fn wire_value(self) -> u8 {
        match self {
            Self::Opus => 1,
            Self::Pcm16 => 2,
        }
    }

    pub fn from_wire_value(value: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|codec| codec.wire_value() == value)
    }
}

/// One encoded frame: `streamID u32 | frameSequence u32 | captureTime u64 | codec u8 | flags u8 (bit 0 key frame) |
/// nalUnitHeaderLength u8 | parameterSetCount u8 | (u16 length, bytes)* | NAL units`.
///
/// NAL units are length-prefixed (`nal_unit_header_length` bytes, big-endian), not Annex B. Key frames carry the
/// parameter sets (VPS/SPS/PPS or SPS/PPS) without start codes. The client shows frames in decode order: no B-frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoPacket {
    pub stream_id: u32,
    pub frame_sequence: u32,
    /// Nanoseconds of the server's monotonic clock, the same clock as `pong.server_time`.
    pub capture_time: u64,
    pub codec: VideoCodec,
    pub is_key_frame: bool,
    pub nal_unit_header_length: u8,
    pub parameter_sets: Vec<Vec<u8>>,
    pub data: Vec<u8>,
}

const KEY_FRAME_FLAG: u8 = 1;

impl VideoPacket {
    pub(crate) fn encode_into(&self, writer: &mut Writer) {
        writer.u32(self.stream_id);
        writer.u32(self.frame_sequence);
        writer.u64(self.capture_time);
        writer.u8(self.codec.wire_value());
        writer.u8(if self.is_key_frame { KEY_FRAME_FLAG } else { 0 });
        writer.u8(self.nal_unit_header_length);
        writer.u8(self.parameter_sets.len() as u8);
        for set in &self.parameter_sets {
            writer.u16(set.len() as u16);
            writer.bytes(set);
        }
        writer.bytes(&self.data);
    }

    pub(crate) fn decode(payload: &[u8]) -> Result<Self, FrameError> {
        let mut reader = Reader::new(payload);
        let stream_id = reader.u32()?;
        let frame_sequence = reader.u32()?;
        let capture_time = reader.u64()?;
        let codec_value = reader.u8()?;
        let codec = VideoCodec::from_wire_value(codec_value).ok_or(FrameError::InvalidCodec(codec_value))?;
        let is_key_frame = reader.u8()? & KEY_FRAME_FLAG != 0;
        let nal_unit_header_length = reader.u8()?;
        let set_count = reader.u8()?;
        let parameter_sets = (0..set_count)
            .map(|_| {
                let length = reader.u16()? as usize;
                reader.bytes(length).map(<[u8]>::to_vec)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            stream_id,
            frame_sequence,
            capture_time,
            codec,
            is_key_frame,
            nal_unit_header_length,
            parameter_sets,
            data: reader.remaining().to_vec(),
        })
    }
}

/// 20 ms (or 10 ms) of sound: `sequence u32 | captureTime u64 | sendTime u64 | codec u8 | frameCount u16 | data`.
/// Opus is one raw packet; PCM16 is interleaved little-endian samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioPacket {
    pub sequence: u32,
    pub capture_time: u64,
    pub send_time: u64,
    pub codec: AudioCodecKind,
    /// Samples per channel.
    pub frame_count: u16,
    pub data: Vec<u8>,
}

impl AudioPacket {
    pub(crate) fn encode_into(&self, writer: &mut Writer) {
        writer.u32(self.sequence);
        writer.u64(self.capture_time);
        writer.u64(self.send_time);
        writer.u8(self.codec.wire_value());
        writer.u16(self.frame_count);
        writer.bytes(&self.data);
    }

    pub(crate) fn decode(payload: &[u8]) -> Result<Self, FrameError> {
        let mut reader = Reader::new(payload);
        let sequence = reader.u32()?;
        let capture_time = reader.u64()?;
        let send_time = reader.u64()?;
        let codec_value = reader.u8()?;
        let codec = AudioCodecKind::from_wire_value(codec_value).ok_or(FrameError::InvalidCodec(codec_value))?;
        let frame_count = reader.u16()?;
        Ok(Self { sequence, capture_time, send_time, codec, frame_count, data: reader.remaining().to_vec() })
    }
}
