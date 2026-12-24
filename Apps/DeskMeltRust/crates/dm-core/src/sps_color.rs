//! The colour description of an H.264 or HEVC sequence parameter set: how a decoder turns its YCbCr into RGB.
//!
//! The Windows server's video processor writes BT.709 at limited range (`DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709`),
//! but Intel's encoders refuse the codec API that would say so, and their SPS says only the range. A decoder that is not
//! told assumes BT.601 for small pictures (ffmpeg for every size), which turns pure red 255 into about 231 (W-20). The
//! server therefore rewrites the VUI's `video_signal_type` to limited range with BT.709 primaries, transfer and matrix
//! (1, 1, 1); a VUI that is missing gets one that says only that. Every other bit is copied as it is.

use dm_protocol::VideoCodec;

use crate::sps_crop::{BitReader, BitWriter, Layout, escape, header_length, is_sps, stop_bit, unescape};

/// What an SPS's VUI says about the colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSignal {
    /// `video_full_range_flag`; `None` without `video_signal_type`.
    pub full_range: Option<bool>,
    /// `colour_primaries`, `transfer_characteristics`, `matrix_coefficients`; `None` without `colour_description`.
    pub colour: Option<(u8, u8, u8)>,
}

/// BT.709 in `colour_primaries`, `transfer_characteristics` and `matrix_coefficients`.
pub const BT709: (u8, u8, u8) = (1, 1, 1);

/// The colour signal of this SPS NAL unit (with its NAL header); `None` for another NAL unit or one that cannot be read.
pub fn video_signal(codec: VideoCodec, sps: &[u8]) -> Option<VideoSignal> {
    let rbsp = rbsp(codec, sps)?;
    let mut reader = VuiPosition::find(codec, &rbsp)?.reader;
    if !reader.flag()? {
        return Some(VideoSignal { full_range: None, colour: None });
    }
    skip_to_signal(&mut reader)?;
    if !reader.flag()? {
        return Some(VideoSignal { full_range: None, colour: None });
    }
    reader.skip(3)?; // video_format
    let full_range = reader.flag()?;
    let colour = if reader.flag()? {
        let mut byte = || Some(reader.bits(8)? as u8);
        Some((byte()?, byte()?, byte()?))
    } else {
        None
    };
    Some(VideoSignal { full_range: Some(full_range), colour })
}

// parity: P-sps-color
/// The SPS NAL unit with its VUI saying limited range and BT.709. `None` when it is not an SPS that can be read.
pub fn declared_bt709(codec: VideoCodec, sps: &[u8]) -> Option<Vec<u8>> {
    let header = sps.get(..header_length(codec))?;
    let rbsp = rbsp(codec, sps)?;
    let VuiPosition { mut reader } = VuiPosition::find(codec, &rbsp)?;
    let vui_flag = reader.position;
    let mut writer = BitWriter::default();
    let copy_from = if reader.flag()? {
        skip_to_signal(&mut reader)?;
        let signal_start = reader.position;
        let video_format = if reader.flag()? {
            let format = reader.bits(3)?;
            reader.skip(1)?; // video_full_range_flag
            if reader.flag()? {
                reader.skip(24)?;
            }
            format
        } else {
            UNSPECIFIED_VIDEO_FORMAT
        };
        writer.copy(&rbsp, 0..signal_start);
        write_signal(&mut writer, video_format);
        reader.position
    } else {
        writer.copy(&rbsp, 0..vui_flag);
        writer.bit(true); // vui_parameters_present_flag
        writer.bit(false); // aspect_ratio_info_present_flag
        writer.bit(false); // overscan_info_present_flag
        write_signal(&mut writer, UNSPECIFIED_VIDEO_FORMAT);
        // H.264: chroma_loc_info, timing_info, nal_hrd, vcl_hrd, pic_struct, bitstream_restriction.
        // HEVC: chroma_loc_info, neutral_chroma_indication, field_seq, frame_field_info, default_display_window,
        // vui_timing_info, bitstream_restriction.
        let absent = match codec {
            VideoCodec::H264 => 6,
            VideoCodec::Hevc => 7,
        };
        for _ in 0..absent {
            writer.bit(false);
        }
        vui_flag + 1
    };
    let stop = stop_bit(&rbsp).filter(|&stop| stop >= copy_from)?;
    writer.copy(&rbsp, copy_from..stop);
    writer.bit(true); // rbsp_stop_one_bit
    let mut nal = header.to_vec();
    nal.extend(escape(&writer.bytes));
    Some(nal)
}

/// `parameter_sets` with the SPS declaring BT.709 (`declared_bt709`); `None` when there is no SPS or it cannot be changed.
pub fn declare_bt709_parameter_sets(codec: VideoCodec, parameter_sets: &[Vec<u8>]) -> Option<Vec<Vec<u8>>> {
    let mut found = false;
    let sets = parameter_sets
        .iter()
        .map(|set| {
            if is_sps(codec, set) {
                found = true;
                declared_bt709(codec, set)
            } else {
                Some(set.clone())
            }
        })
        .collect::<Option<Vec<_>>>()?;
    found.then_some(sets)
}

/// `video_format` 5: unspecified.
const UNSPECIFIED_VIDEO_FORMAT: u32 = 5;

fn write_signal(writer: &mut BitWriter, video_format: u32) {
    writer.bit(true); // video_signal_type_present_flag
    writer.bits(video_format, 3);
    writer.bit(false); // video_full_range_flag: limited
    writer.bit(true); // colour_description_present_flag
    let (primaries, transfer, matrix) = BT709;
    for value in [primaries, transfer, matrix] {
        writer.bits(u32::from(value), 8);
    }
}

fn rbsp(codec: VideoCodec, sps: &[u8]) -> Option<Vec<u8>> {
    if !is_sps(codec, sps) {
        return None;
    }
    Some(unescape(sps.get(header_length(codec)..)?))
}

/// The VUI's fields before `video_signal_type_present_flag`, which H.264 and HEVC share.
fn skip_to_signal(reader: &mut BitReader) -> Option<()> {
    if reader.flag()? {
        // aspect_ratio_idc; 255 is Extended_SAR with its width and height.
        if reader.bits(8)? == 255 {
            reader.skip(32)?;
        }
    }
    if reader.flag()? {
        reader.skip(1)?; // overscan_appropriate_flag
    }
    Some(())
}

/// A reader standing on `vui_parameters_present_flag`.
struct VuiPosition<'a> {
    reader: BitReader<'a>,
}

impl<'a> VuiPosition<'a> {
    fn find(codec: VideoCodec, rbsp: &'a [u8]) -> Option<Self> {
        let (layout, mut reader) = Layout::read_with_reader(codec, rbsp)?;
        if codec == VideoCodec::Hevc {
            skip_hevc_to_vui(&mut reader, &layout)?;
        }
        Some(Self { reader })
    }
}

/// HEVC's SPS fields between `conformance_window` and `vui_parameters_present_flag` (7.3.2.2.1).
fn skip_hevc_to_vui(reader: &mut BitReader, layout: &Layout) -> Option<()> {
    reader.ue()?; // bit_depth_luma_minus8
    reader.ue()?; // bit_depth_chroma_minus8
    let poc_lsb_bits = reader.ue()?.checked_add(4)?; // log2_max_pic_order_cnt_lsb_minus4
    if poc_lsb_bits > 16 {
        return None;
    }
    let sub_layers = layout.max_sub_layers_minus1;
    let first = if reader.flag()? { 0 } else { sub_layers }; // sps_sub_layer_ordering_info_present_flag
    for _ in first..=sub_layers {
        reader.ue()?; // sps_max_dec_pic_buffering_minus1
        reader.ue()?; // sps_max_num_reorder_pics
        reader.ue()?; // sps_max_latency_increase_plus1
    }
    for _ in 0..6 {
        // log2_min_luma_coding_block_size_minus3, log2_diff_max_min_luma_coding_block_size,
        // log2_min_luma_transform_block_size_minus2, log2_diff_max_min_luma_transform_block_size,
        // max_transform_hierarchy_depth_inter, max_transform_hierarchy_depth_intra
        reader.ue()?;
    }
    if reader.flag()? && reader.flag()? {
        // scaling_list_enabled_flag, sps_scaling_list_data_present_flag
        skip_hevc_scaling_list_data(reader)?;
    }
    reader.skip(2)?; // amp_enabled_flag, sample_adaptive_offset_enabled_flag
    if reader.flag()? {
        // pcm_enabled_flag: sample bit depths (4 + 4), two block sizes, loop filter flag.
        reader.skip(8)?;
        reader.ue()?;
        reader.ue()?;
        reader.skip(1)?;
    }
    let sets = reader.ue()?; // num_short_term_ref_pic_sets
    if sets > 64 {
        return None;
    }
    let mut delta_pocs = Vec::with_capacity(sets as usize);
    for index in 0..sets as usize {
        let count = skip_short_term_ref_pic_set(reader, index, &delta_pocs)?;
        delta_pocs.push(count);
    }
    if reader.flag()? {
        // long_term_ref_pics_present_flag
        let count = reader.ue()?; // num_long_term_ref_pics_sps
        if count > 32 {
            return None;
        }
        for _ in 0..count {
            reader.skip(poc_lsb_bits as usize + 1)?; // lt_ref_pic_poc_lsb_sps, used_by_curr_pic_lt_sps_flag
        }
    }
    reader.skip(2)?; // sps_temporal_mvp_enabled_flag, strong_intra_smoothing_enabled_flag
    Some(())
}

/// st_ref_pic_set(index) in an SPS (7.3.7); gives its NumDeltaPocs, which a later set predicted from it needs.
fn skip_short_term_ref_pic_set(reader: &mut BitReader, index: usize, delta_pocs: &[u32]) -> Option<u32> {
    if index != 0 && reader.flag()? {
        // inter_ref_pic_set_prediction_flag: predicted from the set before (delta_idx_minus1 is only in slice headers).
        reader.skip(1)?; // delta_rps_sign
        reader.ue()?; // abs_delta_rps_minus1
        let mut count = 0;
        for _ in 0..=*delta_pocs.get(index - 1)? {
            let used = reader.flag()?; // used_by_curr_pic_flag
            let use_delta = used || reader.flag()?; // use_delta_flag, 1 when absent
            count += u32::from(use_delta);
        }
        return Some(count);
    }
    let negative = reader.ue()?;
    let positive = reader.ue()?;
    if negative > 16 || positive > 16 {
        return None;
    }
    for _ in 0..negative + positive {
        reader.ue()?; // delta_poc_s0/s1_minus1
        reader.skip(1)?; // used_by_curr_pic_s0/s1_flag
    }
    Some(negative + positive)
}

/// scaling_list_data() (7.3.4): only skipped.
fn skip_hevc_scaling_list_data(reader: &mut BitReader) -> Option<()> {
    for size in 0..4u32 {
        let step = if size == 3 { 3 } else { 1 };
        for _ in (0..6).step_by(step) {
            if !reader.flag()? {
                reader.ue()?; // scaling_list_pred_matrix_id_delta
                continue;
            }
            if size > 1 {
                reader.se()?; // scaling_list_dc_coef_minus8
            }
            for _ in 0..64.min(1 << (4 + (size << 1))) {
                reader.se()?; // scaling_list_delta_coef
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sps_crop::picture_size;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap()).collect()
    }

    /// The SPSs of `sps_crop`'s tests (libx264, libx265, VideoToolbox) and one without a VUI, with their picture sizes.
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
            // libx265 without timing or HRD information: a VUI with only the range (ffmpeg 2026-12-13).
            (VideoCodec::Hevc, X265_RANGE_ONLY, (200, 120)),
        ]
        .into_iter()
        .map(|(codec, text, size)| (codec, hex(text), size))
        .collect()
    }

    const DECLARED: VideoSignal = VideoSignal { full_range: Some(false), colour: Some(BT709) };

    #[test]
    fn declares_bt709_and_keeps_the_picture() {
        for (codec, sps, size) in samples() {
            let declared = declared_bt709(codec, &sps).unwrap_or_else(|| panic!("{codec:?} {}", sps.len()));
            assert_eq!(video_signal(codec, &declared), Some(DECLARED), "{codec:?} {}", sps.len());
            assert_eq!(picture_size(codec, &declared), Some(size));
            assert_eq!(&declared[..header_length(codec)], &sps[..header_length(codec)]);
            assert!(!declared[header_length(codec)..].windows(3).any(|b| b[0] == 0 && b[1] == 0 && b[2] <= 2));
            // Declaring again changes nothing.
            assert_eq!(declared_bt709(codec, &declared), Some(declared.clone()));
        }
    }

    #[test]
    fn keeps_the_rest_of_the_vui() {
        // Only the colour fields are written: an SPS grows by the colour description (24 bits), the rest of the
        // signal type (29) or a whole VUI that says only that (H.264 38, HEVC 39); the bits after them are copied.
        for (codec, sps, _) in samples() {
            let declared = declared_bt709(codec, &sps).unwrap();
            let before = unescape(&sps[header_length(codec)..]);
            let after = unescape(&declared[header_length(codec)..]);
            let grown = stop_bit(&after).unwrap() as isize - stop_bit(&before).unwrap() as isize;
            let signal = video_signal(codec, &sps).unwrap();
            let expected: &[isize] = match signal {
                VideoSignal { full_range: None, .. } => &[29, 38, 39],
                VideoSignal { colour: None, .. } => &[24],
                _ => &[0],
            };
            assert!(expected.contains(&grown), "{codec:?} {}: {signal:?} grew {grown} bits", sps.len());
        }
    }

    const X265_RANGE_ONLY: &str = "42010101600000030090000003000003003ca019207965959a4932bc05a004";

    /// The bits of an SPS from `vui_parameters_present_flag` to the stop bit, as `0` and `1`.
    fn vui_bits(codec: VideoCodec, sps: &[u8]) -> String {
        let rbsp = unescape(&sps[header_length(codec)..]);
        let start = VuiPosition::find(codec, &rbsp).unwrap().reader.position;
        (start..=stop_bit(&rbsp).unwrap()).map(|p| if rbsp[p / 8] >> (7 - p % 8) & 1 == 1 { '1' } else { '0' }).collect()
    }

    /// `X265_RANGE_ONLY` with its VUI taken out: no encoder at hand writes an HEVC SPS without one.
    fn hevc_without_vui() -> Vec<u8> {
        let sps = hex(X265_RANGE_ONLY);
        // vui_parameters_present_flag, SAR 1:1, no overscan, the signal type (format 5, limited, no colour
        // description), the seven flags of the rest off; then sps_extension_present_flag and the stop bit.
        assert_eq!(vui_bits(VideoCodec::Hevc, &sps), format!("1{}0{}{}01", "100000001", "110100", "0000000"));
        let rbsp = unescape(&sps[2..]);
        let vui_flag = VuiPosition::find(VideoCodec::Hevc, &rbsp).unwrap().reader.position;
        let mut writer = BitWriter::default();
        writer.copy(&rbsp, 0..vui_flag);
        writer.bits(0b001, 3); // no VUI, sps_extension_present_flag, the stop bit
        let mut nal = sps[..2].to_vec();
        nal.extend(escape(&writer.bytes));
        nal
    }

    #[test]
    fn writes_a_vui_where_there_is_none() {
        let codec = VideoCodec::Hevc;
        let bare = hevc_without_vui();
        assert_eq!(video_signal(codec, &bare), Some(VideoSignal { full_range: None, colour: None }));
        assert_eq!(picture_size(codec, &bare), Some((200, 120)));
        let declared = declared_bt709(codec, &bare).unwrap();
        assert_eq!(video_signal(codec, &declared), Some(DECLARED));
        assert_eq!(picture_size(codec, &declared), Some((200, 120)));
        // A VUI with no aspect ratio or overscan, the signal type with BT.709, the rest off; then what followed.
        let signal = format!("1{:03b}01{:08b}{:08b}{:08b}", 5, 1, 1, 1);
        assert_eq!(vui_bits(codec, &declared), format!("100{signal}0000000{}", "01"));
    }

    /// The cases shared with Swift's `SPSColor` (P-sps-color).
    #[test]
    fn the_cases_shared_with_swift() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/sps-color.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() >= 12);
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let codec = if case["codec"] == "hevc" { VideoCodec::Hevc } else { VideoCodec::H264 };
            let nal = hex(case["nal"].as_str().unwrap());
            let signal = case["signal"].as_object().map(|signal| VideoSignal {
                full_range: signal["fullRange"].as_bool(),
                colour: signal["colour"].as_array().map(|c| {
                    let byte = |index: usize| c[index].as_u64().unwrap() as u8;
                    (byte(0), byte(1), byte(2))
                }),
            });
            assert_eq!(video_signal(codec, &nal), signal, "{name}");
            let declared = case["declared"].as_str().map(hex);
            assert_eq!(declared_bt709(codec, &nal), declared, "{name}");
            if let Some(declared) = declared {
                assert_eq!(video_signal(codec, &declared), Some(DECLARED), "{name}");
                assert_eq!(picture_size(codec, &declared), picture_size(codec, &nal), "{name}");
            }
        }
    }

    #[test]
    fn refuses_what_is_not_an_sps() {
        let pps = hex("68ebe3cb22c0");
        assert_eq!(declared_bt709(VideoCodec::H264, &pps), None);
        assert_eq!(video_signal(VideoCodec::H264, &pps), None);
        let (codec, sps, _) = samples().remove(0);
        assert_eq!(declared_bt709(codec, &sps[..8]), None);
        let sets = declare_bt709_parameter_sets(codec, &[sps.clone(), pps.clone()]).unwrap();
        assert_eq!(video_signal(codec, &sets[0]), Some(DECLARED));
        assert_eq!(sets[1], pps);
        assert_eq!(declare_bt709_parameter_sets(codec, std::slice::from_ref(&pps)), None);
    }
}
