import DMProtocol
import Foundation

// parity: P-sps-color
/// The colour description of an H.264 or HEVC sequence parameter set: how a decoder turns its YCbCr into RGB.
///
/// The Mac server captures BT.709 at limited range and gives VideoToolbox the BT.709 colour properties, but Intel Macs'
/// low-latency H.264 encoder writes no VUI whatever it is told. A decoder that is not told assumes BT.601 for small
/// pictures (ffmpeg for every size), which turns pure red 255 into about 232 (W-20 / G-91). The server therefore
/// rewrites the VUI's `video_signal_type` to limited range with BT.709 primaries, transfer and matrix (1, 1, 1); a VUI
/// that is missing gets one that says only that. Every other bit is copied as it is. Same rule as Rust's
/// `dm_core::sps_color`, which the Windows server uses (shared cases: `Tests/Fixtures/server/sps-color.json`).
public enum SPSColor {
    /// What an SPS's VUI says about the colours.
    public struct VideoSignal: Equatable, Sendable {
        /// `video_full_range_flag`; nil without `video_signal_type`.
        public var fullRange: Bool?
        /// `colour_primaries`, `transfer_characteristics`, `matrix_coefficients`; nil without `colour_description`.
        public var colour: [UInt8]?

        public init(fullRange: Bool?, colour: [UInt8]?) {
            self.fullRange = fullRange
            self.colour = colour
        }
    }

    /// BT.709 in `colour_primaries`, `transfer_characteristics` and `matrix_coefficients`.
    public static let bt709: [UInt8] = [1, 1, 1]

    /// The colour signal of this SPS NAL unit (with its NAL header); nil for another NAL unit or one that cannot be read.
    public static func videoSignal(codec: VideoCodec, sps: [UInt8]) -> VideoSignal? {
        guard let rbsp = rbsp(codec: codec, sps: sps) else { return nil }
        return try? {
            var reader = try vuiReader(codec: codec, rbsp: rbsp)
            guard try reader.flag() else { return VideoSignal(fullRange: nil, colour: nil) }
            try skipToSignal(&reader)
            guard try reader.flag() else { return VideoSignal(fullRange: nil, colour: nil) }
            try reader.skip(3) // video_format
            let fullRange = try reader.flag()
            let colour: [UInt8]? = try reader.flag()
                ? [UInt8(try reader.bits(8)), UInt8(try reader.bits(8)), UInt8(try reader.bits(8))] : nil
            return VideoSignal(fullRange: fullRange, colour: colour)
        }()
    }

    /// The SPS NAL unit with its VUI saying limited range and BT.709. nil when it is not an SPS that can be read.
    public static func declaredBT709(codec: VideoCodec, sps: [UInt8]) -> [UInt8]? {
        guard let rbsp = rbsp(codec: codec, sps: sps) else { return nil }
        return try? {
            var reader = try vuiReader(codec: codec, rbsp: rbsp)
            let vuiFlag = reader.position
            var writer = BitWriter()
            let copyFrom: Int
            if try reader.flag() {
                try skipToSignal(&reader)
                let signalStart = reader.position
                var videoFormat = unspecifiedVideoFormat
                if try reader.flag() {
                    videoFormat = try reader.bits(3)
                    try reader.skip(1) // video_full_range_flag
                    if try reader.flag() { try reader.skip(24) }
                }
                writer.copy(rbsp, 0..<signalStart)
                writeSignal(&writer, videoFormat: videoFormat)
                copyFrom = reader.position
            } else {
                writer.copy(rbsp, 0..<vuiFlag)
                writer.bit(true) // vui_parameters_present_flag
                writer.bit(false) // aspect_ratio_info_present_flag
                writer.bit(false) // overscan_info_present_flag
                writeSignal(&writer, videoFormat: unspecifiedVideoFormat)
                // H.264: chroma_loc_info, timing_info, nal_hrd, vcl_hrd, pic_struct, bitstream_restriction.
                // HEVC: chroma_loc_info, neutral_chroma_indication, field_seq, frame_field_info, default_display_window,
                // vui_timing_info, bitstream_restriction.
                for _ in 0..<(codec == .h264 ? 6 : 7) { writer.bit(false) }
                copyFrom = vuiFlag + 1
            }
            guard let stop = stopBit(rbsp), stop >= copyFrom else { throw End() }
            writer.copy(rbsp, copyFrom..<stop)
            writer.bit(true) // rbsp_stop_one_bit
            return Array(sps.prefix(headerLength(codec))) + escape(writer.bytes)
        }()
    }

    /// `parameterSets` with the SPS declaring BT.709 (`declaredBT709`); nil when there is no SPS or it cannot be changed.
    public static func declareBT709ParameterSets(codec: VideoCodec, _ parameterSets: [Data]) -> [Data]? {
        var found = false
        var sets: [Data] = []
        for set in parameterSets {
            let bytes = [UInt8](set)
            guard isSPS(codec: codec, bytes) else { sets.append(set); continue }
            guard let declared = declaredBT709(codec: codec, sps: bytes) else { return nil }
            found = true
            sets.append(Data(declared))
        }
        return found ? sets : nil
    }

    // MARK: - The VUI's place

    /// `video_format` 5: unspecified.
    private static let unspecifiedVideoFormat: UInt32 = 5

    private static func writeSignal(_ writer: inout BitWriter, videoFormat: UInt32) {
        writer.bit(true) // video_signal_type_present_flag
        writer.bits(videoFormat, count: 3)
        writer.bit(false) // video_full_range_flag: limited
        writer.bit(true) // colour_description_present_flag
        for value in bt709 { writer.bits(UInt32(value), count: 8) }
    }

    private static func headerLength(_ codec: VideoCodec) -> Int { codec == .h264 ? 1 : 2 }

    private static func isSPS(codec: VideoCodec, _ nal: [UInt8]) -> Bool {
        guard let header = nal.first else { return false }
        return codec == .h264 ? header & 0x1F == 7 : (header >> 1) & 0x3F == 33
    }

    private static func rbsp(codec: VideoCodec, sps: [UInt8]) -> [UInt8]? {
        guard isSPS(codec: codec, sps), sps.count >= headerLength(codec) else { return nil }
        return unescape(Array(sps.dropFirst(headerLength(codec))))
    }

    /// The VUI's fields before `video_signal_type_present_flag`, which H.264 and HEVC share.
    private static func skipToSignal(_ reader: inout BitReader) throws {
        if try reader.flag(), try reader.bits(8) == 255 {
            try reader.skip(32) // Extended_SAR: sar_width, sar_height
        }
        if try reader.flag() {
            try reader.skip(1) // overscan_appropriate_flag
        }
    }

    /// A reader standing on `vui_parameters_present_flag`.
    private static func vuiReader(codec: VideoCodec, rbsp: [UInt8]) throws -> BitReader {
        var reader = BitReader(data: rbsp)
        switch codec {
        case .h264:
            try skipH264ToVUI(&reader)
        case .hevc:
            try skipHEVCToVUI(&reader)
        }
        return reader
    }

    /// H.264 profiles whose SPS carries the chroma format, bit depths and scaling lists (7.3.2.1.1).
    private static let h264HighProfiles: Set<UInt32> = [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135]

    /// H.264's SPS fields up to `vui_parameters_present_flag` (7.3.2.1.1).
    private static func skipH264ToVUI(_ reader: inout BitReader) throws {
        let profile = try reader.bits(8)
        try reader.skip(16) // constraint flags, level_idc
        _ = try reader.ue() // seq_parameter_set_id
        if h264HighProfiles.contains(profile) {
            let chromaFormat = try reader.ue()
            if chromaFormat == 3 { try reader.skip(1) } // separate_colour_plane_flag
            _ = try reader.ue() // bit_depth_luma_minus8
            _ = try reader.ue() // bit_depth_chroma_minus8
            try reader.skip(1) // qpprime_y_zero_transform_bypass_flag
            if try reader.flag() {
                for list in 0..<(chromaFormat == 3 ? 12 : 8) {
                    if try reader.flag() { try reader.skipScalingList(list < 6 ? 16 : 64) }
                }
            }
        }
        _ = try reader.ue() // log2_max_frame_num_minus4
        switch try reader.ue() {
        case 0:
            _ = try reader.ue() // log2_max_pic_order_cnt_lsb_minus4
        case 1:
            try reader.skip(1) // delta_pic_order_always_zero_flag
            _ = try reader.se() // offset_for_non_ref_pic
            _ = try reader.se() // offset_for_top_to_bottom_field
            let cycle = try reader.ue()
            guard cycle <= 255 else { throw End() }
            for _ in 0..<cycle { _ = try reader.se() }
        default:
            break
        }
        _ = try reader.ue() // max_num_ref_frames
        try reader.skip(1) // gaps_in_frame_num_value_allowed_flag
        _ = try reader.ue() // pic_width_in_mbs_minus1
        _ = try reader.ue() // pic_height_in_map_units_minus1
        if !(try reader.flag()) { try reader.skip(1) } // frame_mbs_only_flag, mb_adaptive_frame_field_flag
        try reader.skip(1) // direct_8x8_inference_flag
        try skipCropping(&reader)
    }

    /// HEVC's SPS fields up to `vui_parameters_present_flag` (7.3.2.2.1).
    private static func skipHEVCToVUI(_ reader: inout BitReader) throws {
        try reader.skip(4) // sps_video_parameter_set_id
        let subLayers = Int(try reader.bits(3)) // sps_max_sub_layers_minus1
        try reader.skip(1) // sps_temporal_id_nesting_flag
        // profile_tier_level(1, sps_max_sub_layers_minus1): the general profile, tier and level are 96 bits.
        try reader.skip(96)
        var present: [(profile: Bool, level: Bool)] = []
        for _ in 0..<subLayers { present.append((try reader.flag(), try reader.flag())) }
        if subLayers > 0 { try reader.skip(2 * (8 - subLayers)) } // reserved_zero_2bits
        for layer in present {
            if layer.profile { try reader.skip(88) }
            if layer.level { try reader.skip(8) }
        }
        _ = try reader.ue() // sps_seq_parameter_set_id
        if try reader.ue() == 3 { try reader.skip(1) } // chroma_format_idc, separate_colour_plane_flag
        _ = try reader.ue() // pic_width_in_luma_samples
        _ = try reader.ue() // pic_height_in_luma_samples
        try skipCropping(&reader)

        _ = try reader.ue() // bit_depth_luma_minus8
        _ = try reader.ue() // bit_depth_chroma_minus8
        // log2_max_pic_order_cnt_lsb_minus4: checked before adding, as Rust's `checked_add` (a broken SPS must not trap).
        let pocLsbMinus4 = try reader.ue()
        guard pocLsbMinus4 <= 12 else { throw End() }
        let pocLsbBits = pocLsbMinus4 + 4
        let first = try reader.flag() ? 0 : subLayers // sps_sub_layer_ordering_info_present_flag
        for _ in first...subLayers {
            for _ in 0..<3 { _ = try reader.ue() } // max_dec_pic_buffering_minus1, max_num_reorder_pics, max_latency
        }
        // log2_min_luma_coding_block_size_minus3, log2_diff_max_min_luma_coding_block_size,
        // log2_min_luma_transform_block_size_minus2, log2_diff_max_min_luma_transform_block_size,
        // max_transform_hierarchy_depth_inter, max_transform_hierarchy_depth_intra
        for _ in 0..<6 { _ = try reader.ue() }
        if try reader.flag(), try reader.flag() {
            // scaling_list_enabled_flag, sps_scaling_list_data_present_flag
            try skipHEVCScalingListData(&reader)
        }
        try reader.skip(2) // amp_enabled_flag, sample_adaptive_offset_enabled_flag
        if try reader.flag() {
            // pcm_enabled_flag: sample bit depths (4 + 4), two block sizes, loop filter flag.
            try reader.skip(8)
            _ = try reader.ue()
            _ = try reader.ue()
            try reader.skip(1)
        }
        let sets = try reader.ue() // num_short_term_ref_pic_sets
        guard sets <= 64 else { throw End() }
        var deltaPocs: [UInt32] = []
        for index in 0..<Int(sets) {
            deltaPocs.append(try skipShortTermRefPicSet(&reader, index: index, deltaPocs: deltaPocs))
        }
        if try reader.flag() {
            // long_term_ref_pics_present_flag
            let count = try reader.ue() // num_long_term_ref_pics_sps
            guard count <= 32 else { throw End() }
            for _ in 0..<count { try reader.skip(Int(pocLsbBits) + 1) } // lt_ref_pic_poc_lsb_sps, used_by_curr_pic_lt
        }
        try reader.skip(2) // sps_temporal_mvp_enabled_flag, strong_intra_smoothing_enabled_flag
    }

    /// `frame_cropping` (H.264) or `conformance_window` (HEVC): a flag and four offsets.
    private static func skipCropping(_ reader: inout BitReader) throws {
        if try reader.flag() {
            for _ in 0..<4 { _ = try reader.ue() }
        }
    }

    /// st_ref_pic_set(index) in an SPS (7.3.7); gives its NumDeltaPocs, which a later set predicted from it needs.
    private static func skipShortTermRefPicSet(_ reader: inout BitReader, index: Int, deltaPocs: [UInt32]) throws -> UInt32 {
        if index != 0, try reader.flag() {
            // inter_ref_pic_set_prediction_flag: predicted from the set before (delta_idx_minus1 is only in slice headers).
            try reader.skip(1) // delta_rps_sign
            _ = try reader.ue() // abs_delta_rps_minus1
            var count: UInt32 = 0
            for _ in 0...deltaPocs[index - 1] {
                let used = try reader.flag() // used_by_curr_pic_flag
                let useDelta = try used || reader.flag() // use_delta_flag, 1 when absent
                if useDelta { count += 1 }
            }
            return count
        }
        let negative = try reader.ue()
        let positive = try reader.ue()
        guard negative <= 16, positive <= 16 else { throw End() }
        for _ in 0..<(negative + positive) {
            _ = try reader.ue() // delta_poc_s0/s1_minus1
            try reader.skip(1) // used_by_curr_pic_s0/s1_flag
        }
        return negative + positive
    }

    /// scaling_list_data() (7.3.4): only skipped.
    private static func skipHEVCScalingListData(_ reader: inout BitReader) throws {
        for size in 0..<4 {
            for _ in stride(from: 0, to: 6, by: size == 3 ? 3 : 1) {
                guard try reader.flag() else {
                    _ = try reader.ue() // scaling_list_pred_matrix_id_delta
                    continue
                }
                if size > 1 { _ = try reader.se() } // scaling_list_dc_coef_minus8
                for _ in 0..<min(64, 1 << (4 + (size << 1))) { _ = try reader.se() } // scaling_list_delta_coef
            }
        }
    }

    // MARK: - Bits

    private struct End: Error {}

    private struct BitReader {
        let data: [UInt8]
        var position = 0

        mutating func flag() throws -> Bool {
            guard position / 8 < data.count else { throw End() }
            let bit = data[position / 8] >> (7 - UInt8(position % 8)) & 1
            position += 1
            return bit == 1
        }

        mutating func bits(_ count: Int) throws -> UInt32 {
            var value: UInt32 = 0
            for _ in 0..<count { value = value << 1 | (try flag() ? 1 : 0) }
            return value
        }

        mutating func skip(_ count: Int) throws {
            guard count >= 0, position + count <= data.count * 8 else { throw End() }
            position += count
        }

        /// ue(v): Exp-Golomb.
        mutating func ue() throws -> UInt32 {
            var zeros = 0
            while !(try flag()) {
                zeros += 1
                guard zeros <= 31 else { throw End() }
            }
            let value = (UInt64(1) << zeros) - 1 + UInt64(try bits(zeros))
            guard value <= UInt64(UInt32.max) else { throw End() }
            return UInt32(value)
        }

        /// se(v): signed Exp-Golomb.
        mutating func se() throws -> Int64 {
            let code = Int64(try ue())
            return code % 2 == 1 ? (code + 1) / 2 : -(code / 2)
        }

        /// H.264's scaling_list(): only skipped.
        mutating func skipScalingList(_ size: Int) throws {
            var last: Int64 = 8
            var next: Int64 = 8
            for _ in 0..<size {
                if next != 0 {
                    next = ((last + (try se()) + 256) % 256 + 256) % 256
                }
                if next != 0 { last = next }
            }
        }
    }

    private struct BitWriter {
        var bytes: [UInt8] = []
        var length = 0

        mutating func bit(_ value: Bool) {
            if length % 8 == 0 { bytes.append(0) }
            if value { bytes[bytes.count - 1] |= 1 << (7 - UInt8(length % 8)) }
            length += 1
        }

        /// `value`'s lowest `count` bits, the highest first.
        mutating func bits(_ value: UInt32, count: Int) {
            for bit in stride(from: count - 1, through: 0, by: -1) { self.bit(value >> UInt32(bit) & 1 == 1) }
        }

        mutating func copy(_ data: [UInt8], _ range: Range<Int>) {
            for position in range { bit(data[position / 8] >> (7 - UInt8(position % 8)) & 1 == 1) }
        }
    }

    /// The position of `rbsp_stop_one_bit`: the last bit set.
    private static func stopBit(_ rbsp: [UInt8]) -> Int? {
        guard let index = rbsp.lastIndex(where: { $0 != 0 }) else { return nil }
        return index * 8 + 7 - rbsp[index].trailingZeroBitCount
    }

    /// The RBSP of a NAL unit's payload: every `00 00 03` loses its `03` (emulation prevention).
    private static func unescape(_ payload: [UInt8]) -> [UInt8] {
        var rbsp: [UInt8] = []
        rbsp.reserveCapacity(payload.count)
        var zeros = 0
        for byte in payload {
            if zeros >= 2, byte == 3 {
                zeros = 0
                continue
            }
            zeros = byte == 0 ? zeros + 1 : 0
            rbsp.append(byte)
        }
        return rbsp
    }

    /// A NAL unit's payload for an RBSP: `03` after two zeros that a byte of 3 or less follows.
    private static func escape(_ rbsp: [UInt8]) -> [UInt8] {
        var payload: [UInt8] = []
        payload.reserveCapacity(rbsp.count + rbsp.count / 16)
        var zeros = 0
        for byte in rbsp {
            if zeros >= 2, byte <= 3 {
                payload.append(3)
                zeros = 0
            }
            zeros = byte == 0 ? zeros + 1 : 0
            payload.append(byte)
        }
        return payload
    }
}
