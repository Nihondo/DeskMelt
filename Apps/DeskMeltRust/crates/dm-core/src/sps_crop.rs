//! The cropping of an H.264 or HEVC sequence parameter set: what part of the coded picture a decoder shows.
//!
//! Encoders code whole blocks and write how much of the right and bottom edge to cut (H.264 `frame_cropping`, HEVC
//! `conformance_window`), and every decoder applies it. An encoder that takes only some picture sizes is given a larger
//! picture with the content at its top left, and its SPS is changed to cut the rest: the client gets the content's size
//! without knowing (W-115: the HD Graphics 520's Quick Sync H.264 MFT returns nothing for widths or heights that are
//! not multiples of 4). Only the cropping fields change; the bits before and after them are copied as they are.

use dm_protocol::VideoCodec;

/// The picture size a decoder shows for this SPS NAL unit (with its NAL header): the coded size less its cropping.
/// `None` for another NAL unit (a VPS or PPS among the parameter sets) or one that cannot be read.
pub fn picture_size(codec: VideoCodec, sps: &[u8]) -> Option<(u32, u32)> {
    if !is_sps(codec, sps) {
        return None;
    }
    let rbsp = unescape(sps.get(header_length(codec)..)?);
    let layout = Layout::read(codec, &rbsp)?;
    let [left, right, top, bottom] = layout.crop;
    let cut_width = left.checked_add(right)?.checked_mul(layout.unit.0)?;
    let cut_height = top.checked_add(bottom)?.checked_mul(layout.unit.1)?;
    Some((layout.coded.0.checked_sub(cut_width)?, layout.coded.1.checked_sub(cut_height)?))
}

/// The SPS NAL unit with its cropping changed so a decoder shows the top-left `width` x `height` of the coded picture.
/// `None` when it is not an SPS that can be read, crops the left or top edge, or the size is larger than the coded
/// picture or does not fall on the crop unit (2 pixels for 4:2:0).
pub fn cropped_to(codec: VideoCodec, sps: &[u8], (width, height): (u32, u32)) -> Option<Vec<u8>> {
    let header = sps.get(..header_length(codec))?;
    if !is_sps(codec, sps) {
        return None;
    }
    let rbsp = unescape(&sps[header.len()..]);
    let layout = Layout::read(codec, &rbsp)?;
    let [left, _, top, _] = layout.crop;
    if left != 0 || top != 0 || width == 0 || height == 0 || width > layout.coded.0 || height > layout.coded.1 {
        return None;
    }
    let (cut_width, cut_height) = (layout.coded.0 - width, layout.coded.1 - height);
    if !cut_width.is_multiple_of(layout.unit.0) || !cut_height.is_multiple_of(layout.unit.1) {
        return None;
    }
    let (right, bottom) = (cut_width / layout.unit.0, cut_height / layout.unit.1);
    let stop = stop_bit(&rbsp).filter(|&stop| stop >= layout.after_crop)?;
    let mut writer = BitWriter::default();
    writer.copy(&rbsp, 0..layout.crop_flag);
    if right == 0 && bottom == 0 {
        writer.bit(false);
    } else {
        writer.bit(true);
        for offset in [0, right, 0, bottom] {
            writer.ue(offset);
        }
    }
    writer.copy(&rbsp, layout.after_crop..stop);
    // rbsp_trailing_bits: the stop bit, then zeros to the byte's end.
    writer.bit(true);
    let mut nal = header.to_vec();
    nal.extend(escape(&writer.bytes));
    Some(nal)
}

/// `parameter_sets` (as `LengthPrefixedFrame` carries them) with the SPS cropped to `size` (`cropped_to`); `None` when
/// there is no SPS or it cannot be changed.
pub fn crop_parameter_sets(codec: VideoCodec, parameter_sets: &[Vec<u8>], size: (u32, u32)) -> Option<Vec<Vec<u8>>> {
    let mut found = false;
    let sets = parameter_sets
        .iter()
        .map(|set| {
            if is_sps(codec, set) {
                found = true;
                cropped_to(codec, set, size)
            } else {
                Some(set.clone())
            }
        })
        .collect::<Option<Vec<_>>>()?;
    found.then_some(sets)
}

pub(crate) fn header_length(codec: VideoCodec) -> usize {
    match codec {
        VideoCodec::H264 => 1,
        VideoCodec::Hevc => 2,
    }
}

pub(crate) fn is_sps(codec: VideoCodec, nal: &[u8]) -> bool {
    match (codec, nal.first()) {
        (VideoCodec::H264, Some(header)) => header & 0x1F == 7,
        (VideoCodec::Hevc, Some(header)) => (header >> 1) & 0x3F == 33,
        (_, None) => false,
    }
}

// parity: P-sps-color (the reading of an SPS up to its cropping; Swift's `SPSColor` reads the same way)
/// Where the cropping sits in an SPS's RBSP and what it means.
pub(crate) struct Layout {
    /// Bit position of `frame_cropping_flag` / `conformance_window_flag`.
    pub(crate) crop_flag: usize,
    /// Bit position just after the cropping fields.
    pub(crate) after_crop: usize,
    /// The coded picture in luma samples.
    pub(crate) coded: (u32, u32),
    /// Luma samples per unit of crop offset, across and down.
    pub(crate) unit: (u32, u32),
    /// Left, right, top, bottom, in units.
    pub(crate) crop: [u32; 4],
    /// HEVC `sps_max_sub_layers_minus1` (0 for H.264): the SPS fields after the cropping depend on it.
    pub(crate) max_sub_layers_minus1: u32,
}

/// H.264 profiles whose SPS carries the chroma format, bit depths and scaling lists (7.3.2.1.1).
const H264_HIGH_PROFILES: [u32; 13] = [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135];

impl Layout {
    /// The layout of `rbsp`, and a reader standing just after the cropping fields.
    pub(crate) fn read_with_reader(codec: VideoCodec, rbsp: &[u8]) -> Option<(Self, BitReader<'_>)> {
        let mut reader = BitReader { data: rbsp, position: 0 };
        let layout = match codec {
            VideoCodec::H264 => Self::read_h264(&mut reader),
            VideoCodec::Hevc => Self::read_hevc(&mut reader),
        }?;
        Some((layout, reader))
    }

    fn read(codec: VideoCodec, rbsp: &[u8]) -> Option<Self> {
        Some(Self::read_with_reader(codec, rbsp)?.0)
    }

    fn read_h264(reader: &mut BitReader) -> Option<Self> {
        let profile = reader.bits(8)?;
        reader.skip(16)?; // constraint flags, level_idc
        reader.ue()?; // seq_parameter_set_id
        let mut chroma_format = 1;
        let mut separate_planes = false;
        if H264_HIGH_PROFILES.contains(&profile) {
            chroma_format = reader.ue()?;
            if chroma_format == 3 {
                separate_planes = reader.flag()?;
            }
            reader.ue()?; // bit_depth_luma_minus8
            reader.ue()?; // bit_depth_chroma_minus8
            reader.skip(1)?; // qpprime_y_zero_transform_bypass_flag
            if reader.flag()? {
                for list in 0..if chroma_format == 3 { 12 } else { 8 } {
                    if reader.flag()? {
                        reader.scaling_list(if list < 6 { 16 } else { 64 })?;
                    }
                }
            }
        }
        reader.ue()?; // log2_max_frame_num_minus4
        match reader.ue()? {
            0 => {
                reader.ue()?; // log2_max_pic_order_cnt_lsb_minus4
            }
            1 => {
                reader.skip(1)?; // delta_pic_order_always_zero_flag
                reader.se()?; // offset_for_non_ref_pic
                reader.se()?; // offset_for_top_to_bottom_field
                let cycle = reader.ue()?;
                if cycle > 255 {
                    return None;
                }
                for _ in 0..cycle {
                    reader.se()?;
                }
            }
            _ => {}
        }
        reader.ue()?; // max_num_ref_frames
        reader.skip(1)?; // gaps_in_frame_num_value_allowed_flag
        let width_in_macroblocks = reader.ue()?.checked_add(1)?;
        let height_in_map_units = reader.ue()?.checked_add(1)?;
        let frame_macroblocks_only = reader.flag()?;
        if !frame_macroblocks_only {
            reader.skip(1)?; // mb_adaptive_frame_field_flag
        }
        reader.skip(1)?; // direct_8x8_inference_flag
        let field_factor = if frame_macroblocks_only { 1 } else { 2 };
        let chroma_array = if separate_planes { 0 } else { chroma_format };
        let (sub_width, sub_height) = chroma_subsampling(chroma_array);
        let coded = (width_in_macroblocks.checked_mul(16)?, height_in_map_units.checked_mul(16 * field_factor)?);
        Self::read_crop(reader, coded, (sub_width, sub_height * field_factor))
    }

    fn read_hevc(reader: &mut BitReader) -> Option<Self> {
        reader.skip(4)?; // sps_video_parameter_set_id
        let sub_layers = reader.bits(3)? as usize; // sps_max_sub_layers_minus1
        reader.skip(1)?; // sps_temporal_id_nesting_flag
        // profile_tier_level(1, sps_max_sub_layers_minus1): the general profile, tier and level are 96 bits.
        reader.skip(96)?;
        let mut present = Vec::with_capacity(sub_layers);
        for _ in 0..sub_layers {
            present.push((reader.flag()?, reader.flag()?));
        }
        if sub_layers > 0 {
            reader.skip(2 * (8 - sub_layers))?; // reserved_zero_2bits
        }
        for (profile, level) in present {
            if profile {
                reader.skip(88)?;
            }
            if level {
                reader.skip(8)?;
            }
        }
        reader.ue()?; // sps_seq_parameter_set_id
        let chroma_format = reader.ue()?;
        let separate_planes = chroma_format == 3 && reader.flag()?;
        let width = reader.ue()?;
        let height = reader.ue()?;
        let unit = chroma_subsampling(if separate_planes { 0 } else { chroma_format });
        let layout = Self::read_crop(reader, (width, height), unit)?;
        Some(Self { max_sub_layers_minus1: sub_layers as u32, ..layout })
    }

    fn read_crop(reader: &mut BitReader, coded: (u32, u32), unit: (u32, u32)) -> Option<Self> {
        let crop_flag = reader.position;
        let crop = if reader.flag()? { [reader.ue()?, reader.ue()?, reader.ue()?, reader.ue()?] } else { [0; 4] };
        Some(Self { crop_flag, after_crop: reader.position, coded, unit, crop, max_sub_layers_minus1: 0 })
    }
}

/// SubWidthC and SubHeightC for a `ChromaArrayType` (0 for monochrome or separately coded planes).
fn chroma_subsampling(chroma_array: u32) -> (u32, u32) {
    match chroma_array {
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    }
}

pub(crate) struct BitReader<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) position: usize,
}

impl BitReader<'_> {
    pub(crate) fn flag(&mut self) -> Option<bool> {
        let byte = *self.data.get(self.position / 8)?;
        let bit = byte >> (7 - self.position % 8) & 1;
        self.position += 1;
        Some(bit == 1)
    }

    pub(crate) fn bits(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0u32, |value, _| Some(value << 1 | u32::from(self.flag()?)))
    }

    pub(crate) fn skip(&mut self, count: usize) -> Option<()> {
        let end = self.position.checked_add(count)?;
        (end <= self.data.len() * 8).then(|| self.position = end)
    }

    /// ue(v): Exp-Golomb.
    pub(crate) fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let rest = u64::from(self.bits(zeros)?);
        u32::try_from((1u64 << zeros) - 1 + rest).ok()
    }

    /// se(v): signed Exp-Golomb.
    pub(crate) fn se(&mut self) -> Option<i64> {
        let code = i64::from(self.ue()?);
        Some(if code % 2 == 1 { (code + 1) / 2 } else { -(code / 2) })
    }

    /// scaling_list(): only skipped.
    pub(crate) fn scaling_list(&mut self, size: usize) -> Option<()> {
        let (mut last, mut next) = (8i64, 8i64);
        for _ in 0..size {
            if next != 0 {
                next = (last + self.se()? + 256).rem_euclid(256);
            }
            if next != 0 {
                last = next;
            }
        }
        Some(())
    }
}

#[derive(Default)]
pub(crate) struct BitWriter {
    pub(crate) bytes: Vec<u8>,
    length: usize,
}

impl BitWriter {
    pub(crate) fn bit(&mut self, value: bool) {
        if self.length.is_multiple_of(8) {
            self.bytes.push(0);
        }
        if value {
            *self.bytes.last_mut().expect("pushed above") |= 1 << (7 - self.length % 8);
        }
        self.length += 1;
    }

    pub(crate) fn ue(&mut self, value: u32) {
        let code = u64::from(value) + 1;
        let length = 64 - code.leading_zeros();
        for _ in 1..length {
            self.bit(false);
        }
        for bit in (0..length).rev() {
            self.bit(code >> bit & 1 == 1);
        }
    }

    /// `value`'s lowest `count` bits, the highest first.
    pub(crate) fn bits(&mut self, value: u32, count: u32) {
        for bit in (0..count).rev() {
            self.bit(value >> bit & 1 == 1);
        }
    }

    pub(crate) fn copy(&mut self, data: &[u8], range: std::ops::Range<usize>) {
        for position in range {
            self.bit(data[position / 8] >> (7 - position % 8) & 1 == 1);
        }
    }
}

/// The position of `rbsp_stop_one_bit`: the last bit set (zero bytes after it, such as `cabac_zero_word`s, are left out).
pub(crate) fn stop_bit(rbsp: &[u8]) -> Option<usize> {
    let index = rbsp.iter().rposition(|&byte| byte != 0)?;
    Some(index * 8 + 7 - rbsp[index].trailing_zeros() as usize)
}

/// The RBSP of a NAL unit's payload: every `00 00 03` loses its `03` (emulation prevention).
pub(crate) fn unescape(payload: &[u8]) -> Vec<u8> {
    let mut rbsp = Vec::with_capacity(payload.len());
    let mut zeros = 0;
    for &byte in payload {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        rbsp.push(byte);
    }
    rbsp
}

/// A NAL unit's payload for an RBSP: `03` after two zeros that a byte of 3 or less follows.
pub(crate) fn escape(rbsp: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(rbsp.len() + rbsp.len() / 16);
    let mut zeros = 0;
    for &byte in rbsp {
        if zeros >= 2 && byte <= 3 {
            payload.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        payload.push(byte);
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap()).collect()
    }

    /// SPSs written by libx264 (High, Baseline), libx265 and VideoToolbox (ffmpeg 2026-12-11), with the size ffprobe
    /// reports for each stream. Several contain emulation prevention bytes.
    fn samples() -> Vec<(VideoCodec, Vec<u8>, (u32, u32))> {
        [
            (VideoCodec::H264, "6764001facd940fc12fb97016a04040280000003008000001e078c18cb", (1004, 584)),
            (VideoCodec::H264, "67640028acd940780227e5c05a810100a0000003002000000781e30632c0", (1920, 1080)),
            (VideoCodec::H264, "6742c01fd900fc12fb970110000003001000000303c0f1832480", (1004, 584)),
            (VideoCodec::H264, "2764001fac5680fc12fb95", (1004, 584)),
            (
                VideoCodec::Hevc,
                "42010101600000030090000003000003005da007e2009277e5959a4932bc05a810100820000003002000000303c1",
                (1004, 584),
            ),
            (
                VideoCodec::Hevc,
                "420101016000000300900000030000030078a003c08010e596566924caf016a040402080000003008000000f04",
                (1920, 1080),
            ),
            (
                VideoCodec::Hevc,
                "420101016000000300b0000003000003005da007e20094772e205ee45914bff2e7f13fac05a810101004",
                (1004, 584),
            ),
        ]
        .into_iter()
        .map(|(codec, text, size)| (codec, hex(text), size))
        .collect()
    }

    /// The bits after the cropping fields, up to the stop bit: what a rewrite must keep.
    fn rest(codec: VideoCodec, sps: &[u8]) -> Vec<bool> {
        let rbsp = unescape(&sps[header_length(codec)..]);
        let layout = Layout::read(codec, &rbsp).unwrap();
        let stop = stop_bit(&rbsp).unwrap();
        (layout.after_crop..stop).map(|position| rbsp[position / 8] >> (7 - position % 8) & 1 == 1).collect()
    }

    fn has_start_code_emulation(payload: &[u8]) -> bool {
        payload.windows(3).any(|bytes| bytes[0] == 0 && bytes[1] == 0 && bytes[2] <= 2)
    }

    #[test]
    fn reads_the_picture_size_ffprobe_reports() {
        for (codec, sps, size) in samples() {
            assert_eq!(picture_size(codec, &sps), Some(size), "{}", sps.len());
        }
    }

    #[test]
    fn writing_the_same_size_gives_the_same_bytes() {
        for (codec, sps, size) in samples() {
            assert_eq!(cropped_to(codec, &sps, size).as_deref(), Some(&sps[..]));
        }
    }

    #[test]
    fn crops_to_a_smaller_size_and_keeps_every_other_bit() {
        for (codec, sps, (width, height)) in samples() {
            for target in [(width - 2, height - 2), (width - 6, height), (width, height - 4)] {
                let cropped = cropped_to(codec, &sps, target).unwrap();
                assert_eq!(picture_size(codec, &cropped), Some(target));
                assert_eq!(&cropped[..header_length(codec)], &sps[..header_length(codec)]);
                assert_eq!(rest(codec, &cropped), rest(codec, &sps));
                assert!(!has_start_code_emulation(&cropped[header_length(codec)..]));
                assert_ne!(cropped.last(), Some(&0));
                // And back.
                assert_eq!(cropped_to(codec, &cropped, (width, height)), Some(sps.clone()));
            }
        }
    }

    #[test]
    fn refuses_what_it_cannot_express() {
        let (codec, sps, (width, height)) = samples().remove(0);
        // Coded 1008x592: larger, odd and empty sizes cannot be shown by cropping.
        assert_eq!(cropped_to(codec, &sps, (1010, height)), None);
        assert_eq!(cropped_to(codec, &sps, (width - 1, height)), None);
        assert_eq!(cropped_to(codec, &sps, (0, height)), None);
        assert!(cropped_to(codec, &sps, (1008, 592)).is_some());
        // Not an SPS, cut short, or the other codec's.
        assert_eq!(cropped_to(codec, &hex("68ebe3cb22c0"), (width, height)), None);
        assert_eq!(cropped_to(codec, &sps[..8], (width, height)), None);
        assert_eq!(cropped_to(VideoCodec::Hevc, &sps, (width, height)), None);
    }

    #[test]
    fn crops_the_sps_among_the_parameter_sets() {
        let (codec, sps, _) = samples().remove(0);
        let pps = hex("68ebe3cb22c0");
        let sets = crop_parameter_sets(codec, &[sps.clone(), pps.clone()], (1002, 582)).unwrap();
        assert_eq!(picture_size(codec, &sets[0]), Some((1002, 582)));
        assert_eq!(sets[1], pps);
        assert_eq!(crop_parameter_sets(codec, std::slice::from_ref(&pps), (1002, 582)), None);
        // Only the SPS gives a size: the probe asks every parameter set (agy review R4).
        assert_eq!(picture_size(codec, &pps), None);
        assert_eq!(picture_size(VideoCodec::Hevc, &hex("40010c01ffff016000000300900000030000030078959809")), None);
        assert_eq!(picture_size(VideoCodec::Hevc, &hex("4401c172b46240")), None);
    }

    #[test]
    fn emulation_prevention_round_trips() {
        let rbsp = [0, 0, 0, 0, 1, 0, 0, 2, 0, 0, 3, 0, 0, 4, 7];
        let payload = escape(&rbsp);
        assert!(!has_start_code_emulation(&payload));
        assert_eq!(unescape(&payload), rbsp);
    }
}
