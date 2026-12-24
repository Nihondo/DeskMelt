//! Media Foundation's encoders write Annex B (NAL units after `00 00 01` start codes, parameter sets in the stream);
//! `VideoPacket` carries NAL units with a 4-byte big-endian length and the parameter sets apart, as VideoToolbox gives
//! them to the Mac server.

use dm_protocol::VideoCodec;

/// The length prefix written for each NAL unit (`VideoPacket.nal_unit_header_length`).
pub const NAL_LENGTH_SIZE: u8 = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LengthPrefixedFrame {
    /// VPS, SPS, PPS (HEVC) or SPS, PPS (H.264), without start codes, in that order.
    pub parameter_sets: Vec<Vec<u8>>,
    /// The other NAL units, each after its length.
    pub data: Vec<u8>,
    /// The frame starts a new sequence (an IDR or other random-access picture).
    pub is_key_frame: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NalRole {
    /// Order among the parameter sets.
    ParameterSet(u8),
    KeyFrameSlice,
    Other,
    /// Access unit delimiters: VideoToolbox does not write them, so the client never gets them.
    Dropped,
}

fn role(codec: VideoCodec, nal: &[u8]) -> NalRole {
    let Some(&header) = nal.first() else { return NalRole::Dropped };
    match codec {
        VideoCodec::H264 => match header & 0x1F {
            7 => NalRole::ParameterSet(0),
            8 => NalRole::ParameterSet(1),
            5 => NalRole::KeyFrameSlice,
            9 => NalRole::Dropped,
            _ => NalRole::Other,
        },
        VideoCodec::Hevc => match (header >> 1) & 0x3F {
            32 => NalRole::ParameterSet(0),
            33 => NalRole::ParameterSet(1),
            34 => NalRole::ParameterSet(2),
            16..=21 => NalRole::KeyFrameSlice,
            35 => NalRole::Dropped,
            _ => NalRole::Other,
        },
    }
}

/// The parameter sets and the length-prefixed NAL units of a `VideoPacket` as an Annex B stream (`00 00 00 01` before
/// each NAL unit): what the Windows decoders take. Parameter sets are written first, as the packet carries them (key
/// frames only). `None` when a length runs past the data or is zero, or the length prefix is not 1 to 4 bytes.
pub fn to_annex_b(parameter_sets: &[Vec<u8>], nal_unit_header_length: u8, data: &[u8]) -> Option<Vec<u8>> {
    const START_CODE: [u8; 4] = [0, 0, 0, 1];
    let prefix = usize::from(nal_unit_header_length);
    if !(1..=4).contains(&prefix) {
        return None;
    }
    let mut stream = Vec::with_capacity(data.len() + parameter_sets.iter().map(|set| set.len() + 4).sum::<usize>());
    for set in parameter_sets {
        stream.extend_from_slice(&START_CODE);
        stream.extend_from_slice(set);
    }
    let mut rest = data;
    while !rest.is_empty() {
        if rest.len() < prefix {
            return None;
        }
        let length = rest[..prefix].iter().fold(0usize, |length, &byte| (length << 8) | usize::from(byte));
        rest = &rest[prefix..];
        if length == 0 || length > rest.len() {
            return None;
        }
        stream.extend_from_slice(&START_CODE);
        stream.extend_from_slice(&rest[..length]);
        rest = &rest[length..];
    }
    Some(stream)
}

/// The NAL units of an Annex B stream, without start codes and trailing zero bytes.
pub fn nal_units(stream: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut index = 0;
    while index + 3 <= stream.len() {
        if stream[index] == 0 && stream[index + 1] == 0 && stream[index + 2] == 1 {
            starts.push(index + 3);
            index += 3;
        } else {
            index += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(position, &start)| {
            let end = starts.get(position + 1).map_or(stream.len(), |&next| next - 3);
            let mut nal = &stream[start..end];
            while let [rest @ .., 0] = nal {
                nal = rest;
            }
            nal
        })
        .filter(|nal| !nal.is_empty())
        .collect()
}

/// One encoded frame (an access unit) in the client's form.
pub fn to_length_prefixed(codec: VideoCodec, stream: &[u8]) -> LengthPrefixedFrame {
    let mut frame = LengthPrefixedFrame::default();
    let mut parameter_sets: Vec<(u8, &[u8])> = Vec::new();
    for nal in nal_units(stream) {
        match role(codec, nal) {
            NalRole::ParameterSet(order) => parameter_sets.push((order, nal)),
            NalRole::Dropped => {}
            nal_role => {
                frame.is_key_frame |= nal_role == NalRole::KeyFrameSlice;
                frame.data.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                frame.data.extend_from_slice(nal);
            }
        }
    }
    parameter_sets.sort_by_key(|&(order, _)| order);
    frame.parameter_sets = parameter_sets.into_iter().map(|(_, nal)| nal.to_vec()).collect();
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_three_and_four_byte_start_codes() {
        let stream = [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 0, 1, 0x65, 4, 0, 0];
        assert_eq!(nal_units(&stream), [&[0x67, 1, 2][..], &[0x68, 3], &[0x65, 4]]);
        assert!(nal_units(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn h264_key_frame() {
        let stream = [
            0, 0, 0, 1, 0x09, 0xF0, // access unit delimiter
            0, 0, 0, 1, 0x68, 0xCE, // PPS before SPS
            0, 0, 0, 1, 0x67, 0x64, 0x00, 0x1F, // SPS
            0, 0, 0, 1, 0x06, 0x05, // SEI
            0, 0, 1, 0x65, 0x88, 0x84, // IDR slice
        ];
        let frame = to_length_prefixed(VideoCodec::H264, &stream);
        assert_eq!(frame.parameter_sets, [vec![0x67, 0x64, 0x00, 0x1F], vec![0x68, 0xCE]]);
        assert_eq!(frame.data, [0, 0, 0, 2, 0x06, 0x05, 0, 0, 0, 3, 0x65, 0x88, 0x84]);
        assert!(frame.is_key_frame);
    }

    #[test]
    fn h264_delta_frame() {
        let frame = to_length_prefixed(VideoCodec::H264, &[0, 0, 1, 0x41, 0x9A, 0x02]);
        assert!(frame.parameter_sets.is_empty());
        assert_eq!(frame.data, [0, 0, 0, 3, 0x41, 0x9A, 0x02]);
        assert!(!frame.is_key_frame);
    }

    #[test]
    fn hevc_key_frame() {
        // NAL type is bits 1…6 of the first header byte: VPS 32 (0x40), SPS 33 (0x42), PPS 34 (0x44), IDR_W_RADL 19 (0x26).
        let stream = [
            0, 0, 0, 1, 0x46, 0x01, 0x10, // AUD (35)
            0, 0, 0, 1, 0x42, 0x01, 0xAA, // SPS
            0, 0, 0, 1, 0x40, 0x01, 0xBB, // VPS
            0, 0, 0, 1, 0x44, 0x01, 0xCC, // PPS
            0, 0, 0, 1, 0x26, 0x01, 0xDD, // IDR
        ];
        let frame = to_length_prefixed(VideoCodec::Hevc, &stream);
        assert_eq!(frame.parameter_sets, [vec![0x40, 0x01, 0xBB], vec![0x42, 0x01, 0xAA], vec![0x44, 0x01, 0xCC]]);
        assert_eq!(frame.data, [0, 0, 0, 3, 0x26, 0x01, 0xDD]);
        assert!(frame.is_key_frame);
        let delta = to_length_prefixed(VideoCodec::Hevc, &[0, 0, 1, 0x02, 0x01, 0xEE]); // TRAIL_R (1)
        assert!(!delta.is_key_frame);
    }

    #[test]
    fn annex_b_from_a_key_frame_packet() {
        let frame = to_length_prefixed(
            VideoCodec::H264,
            &[0, 0, 0, 1, 0x67, 0x64, 0x00, 0, 0, 0, 1, 0x68, 0xEE, 0, 0, 1, 0x65, 0x88, 0x84],
        );
        let stream = to_annex_b(&frame.parameter_sets, NAL_LENGTH_SIZE, &frame.data).unwrap();
        // Trailing zero bytes of a NAL unit belong to the next start code, so the SPS is 67 64.
        assert_eq!(stream, [0, 0, 0, 1, 0x67, 0x64, 0, 0, 0, 1, 0x68, 0xEE, 0, 0, 0, 1, 0x65, 0x88, 0x84]);
        // Back to the packet's form: the same parameter sets and data.
        assert_eq!(to_length_prefixed(VideoCodec::H264, &stream), frame);
    }

    #[test]
    fn annex_b_from_a_delta_frame_with_two_nal_units() {
        let data = [0, 0, 0, 2, 0x06, 0x05, 0, 0, 0, 3, 0x41, 0x9A, 0x02];
        let stream = to_annex_b(&[], 4, &data).unwrap();
        assert_eq!(stream, [0, 0, 0, 1, 0x06, 0x05, 0, 0, 0, 1, 0x41, 0x9A, 0x02]);
    }

    #[test]
    fn annex_b_reads_shorter_length_prefixes() {
        assert_eq!(to_annex_b(&[], 2, &[0, 2, 0x41, 0x9A]).unwrap(), [0, 0, 0, 1, 0x41, 0x9A]);
        assert_eq!(to_annex_b(&[], 1, &[3, 0x41, 0x9A, 0x02]).unwrap(), [0, 0, 0, 1, 0x41, 0x9A, 0x02]);
    }

    #[test]
    fn annex_b_refuses_broken_lengths() {
        assert!(to_annex_b(&[], 4, &[0, 0, 0, 9, 0x41]).is_none(), "length past the data");
        assert!(to_annex_b(&[], 4, &[0, 0, 0, 0]).is_none(), "zero length");
        assert!(to_annex_b(&[], 4, &[0, 0, 1]).is_none(), "truncated prefix");
        assert!(to_annex_b(&[], 0, &[1, 0x41]).is_none(), "no prefix size");
        assert!(to_annex_b(&[], 5, &[1, 0x41]).is_none(), "prefix too long");
        assert_eq!(to_annex_b(&[], 4, &[]).unwrap(), Vec::<u8>::new(), "an empty frame is an empty stream");
    }
}
