import CoreMedia
import DMProtocol
import Foundation
@preconcurrency import VideoToolbox

/// Whether this device decodes a video codec in hardware or software.
public enum VideoDecodeSupport: Equatable, Sendable {
    case hardware
    case software
}

/// Whether this Mac encodes a video codec in hardware (and with low-latency rate control).
public enum VideoEncodeSupport: Equatable, Sendable {
    case hardwareLowLatency
    case hardware
    case unavailable
}

public enum VideoHardwareCapabilities {
    /// Whether VideoToolbox decodes `codec` in hardware on this device.
    public static func decodeSupport(for codec: VideoCodec) -> VideoDecodeSupport {
        let codecType: CMVideoCodecType = switch codec {
        case .hevc: kCMVideoCodecType_HEVC
        case .h264: kCMVideoCodecType_H264
        }
        return VTIsHardwareDecodeSupported(codecType) ? .hardware : .software
    }

    #if os(macOS)
    /// Probes VideoToolbox hardware encoding for `codec`, checking low-latency rate control first.
    /// Uses the same session specification as `VideoEncoder` without encoding a frame.
    public static func encodeSupport(for codec: VideoCodec) -> VideoEncodeSupport {
        if canCreateHardwareEncoder(codec: codec, lowLatency: true) {
            return .hardwareLowLatency
        }
        if canCreateHardwareEncoder(codec: codec, lowLatency: false) {
            return .hardware
        }
        return .unavailable
    }

    private static func canCreateHardwareEncoder(codec: VideoCodec, lowLatency: Bool) -> Bool {
        var specification: [CFString: Any] = [
            kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: true,
        ]
        if lowLatency {
            specification[kVTVideoEncoderSpecification_EnableLowLatencyRateControl] = true
        }
        let codecType: CMVideoCodecType = switch codec {
        case .hevc: kCMVideoCodecType_HEVC
        case .h264: kCMVideoCodecType_H264
        }
        var session: VTCompressionSession?
        let status = VTCompressionSessionCreate(
            allocator: nil,
            width: 1280,
            height: 720,
            codecType: codecType,
            encoderSpecification: specification as CFDictionary,
            imageBufferAttributes: nil,
            compressedDataAllocator: nil,
            outputCallback: nil,
            refcon: nil,
            compressionSessionOut: &session
        )
        if let session {
            VTCompressionSessionInvalidate(session)
        }
        return status == noErr && session != nil
    }
    #endif
}
