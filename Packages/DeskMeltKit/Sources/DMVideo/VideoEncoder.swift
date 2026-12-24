@preconcurrency import CoreMedia
@preconcurrency import CoreVideo
import DMProtocol
import Foundation
import os
@preconcurrency import VideoToolbox

/// Output of `VideoEncoder` for one frame.
public struct EncodedFrame: Sendable {
    public var codec: VideoCodec
    public var isKeyFrame: Bool
    public var captureTime: UInt64
    public var nalUnitHeaderLength: UInt8
    /// VPS/SPS/PPS (HEVC) or SPS/PPS (H.264); filled on key frames only.
    public var parameterSets: [Data]
    public var data: Data
}

extension VideoPacket {
    public init(streamID: UInt32, frameSequence: UInt32, frame: EncodedFrame) {
        self.init(streamID: streamID, frameSequence: frameSequence, captureTime: frame.captureTime, codec: frame.codec,
                  isKeyFrame: frame.isKeyFrame, nalUnitHeaderLength: frame.nalUnitHeaderLength,
                  parameterSets: frame.parameterSets, data: frame.data)
    }
}

public enum VideoEncoderError: Error, Equatable {
    case sessionCreationFailed(OSStatus)
    case encodeFailed(OSStatus)
    case missingData
}

/// Real-time hardware encoder (HEVC or H.264) without B-frames. Key frames are produced on demand only.
public final class VideoEncoder: @unchecked Sendable {
    public struct Configuration: Sendable, Equatable {
        public var codec: VideoCodec
        public var lowLatency: Bool
        public var width: Int
        public var height: Int
        public var frameRate: Int
        public var bitRate: Int
        /// VideoToolbox's software encoder (never low-latency): the hardware one could not be made for this size or
        /// drops every frame of it (G-92: an Intel Mac's low-latency H.264 encoder for heights 129–144).
        public var isSoftware: Bool

        public init(codec: VideoCodec, lowLatency: Bool, width: Int, height: Int, frameRate: Int, bitRate: Int? = nil,
                    isSoftware: Bool = false) {
            self.codec = codec
            self.lowLatency = lowLatency && !isSoftware
            self.width = width
            self.height = height
            self.frameRate = frameRate
            self.bitRate = bitRate ?? Self.recommendedBitRate(codec: codec, width: width, height: height, frameRate: frameRate)
            self.isSoftware = isSoftware
        }

        /// Bits per pixel per frame chosen from the Phase 0 measurements (about 20 Mbps for HEVC at 3200x2000@60).
        public static func recommendedBitRate(codec: VideoCodec, width: Int, height: Int, frameRate: Int) -> Int {
            let bitsPerPixel = codec == .hevc ? 0.06 : 0.1
            let rate = Double(width * height * frameRate) * bitsPerPixel
            return Int(min(max(rate, 4_000_000), 40_000_000))
        }
    }

    public typealias Completion = @Sendable (Result<EncodedFrame, Error>?) -> Void

    /// Configuration in effect. `lowLatency` is false when the low-latency encoder could not be created, and
    /// `isSoftware` true when no hardware encoder could take the size.
    public private(set) var configuration: Configuration
    private let session: VTCompressionSession

    /// Tries the low-latency hardware encoder, the ordinary hardware encoder, then the software encoder. A hardware
    /// session that drops its trial frame is passed over (`hardwareTakesFrames`).
    public init(configuration requested: Configuration) throws {
        var failure = VideoEncoderError.sessionCreationFailed(kVTVideoEncoderNotAvailableNowErr)
        for candidate in Self.candidates(for: requested) {
            // A size the hardware encoder is known to drop is not tried again: making and invalidating such a session
            // costs a thread about 14 s (review 2b84075..88e8c73, agy R5).
            if !candidate.isSoftware, Self.knownTrialResult(candidate) == false { continue }
            let session: VTCompressionSession
            do {
                session = try Self.makeSession(candidate)
            } catch {
                failure = error as? VideoEncoderError ?? failure
                continue
            }
            guard candidate.isSoftware || Self.hardwareTakesFrames(session, candidate) else {
                // Invalidating waits for the dropped trial frame, which the encoder reports about 14 s later.
                nonisolated(unsafe) let rejected = session
                DispatchQueue.global(qos: .utility).async { VTCompressionSessionInvalidate(rejected) }
                continue
            }
            self.configuration = candidate
            self.session = session
            return
        }
        throw failure
    }

    static func candidates(for requested: Configuration) -> [Configuration] {
        var hardware = requested
        hardware.lowLatency = false
        var software = hardware
        software.isSoftware = true
        if requested.isSoftware { return [software] }
        return requested.lowLatency ? [requested, hardware, software] : [hardware, software]
    }

    /// Whether a hardware session puts out a trial frame of its size. Only on Intel Macs, where the low-latency H.264
    /// encoder takes heights 129–144 but drops every frame and says so only when the next frame comes or about 14 s
    /// later (G-92): a still dialog stayed black. Apple silicon encoded every size tried. The answer is kept per size
    /// and setting.
    private static func hardwareTakesFrames(_ session: VTCompressionSession, _ configuration: Configuration) -> Bool {
        #if arch(x86_64)
        if let known = knownTrialResult(configuration) { return known }
        let takesFrames = encodesTrialFrame(session, width: configuration.width, height: configuration.height)
        trialResults.withLock { $0[TrialKey(configuration)] = takesFrames }
        return takesFrames
        #else
        return true
        #endif
    }

    /// What a trial of this hardware setting and size gave before, nil when there was none (always nil on Apple silicon).
    private static func knownTrialResult(_ configuration: Configuration) -> Bool? {
        #if arch(x86_64)
        trialResults.withLock { $0[TrialKey(configuration)] }
        #else
        nil
        #endif
    }

    private struct TrialKey: Hashable {
        var codec: VideoCodec
        var lowLatency: Bool
        var width: Int
        var height: Int

        init(_ configuration: Configuration) {
            codec = configuration.codec
            lowLatency = configuration.lowLatency
            width = configuration.width
            height = configuration.height
        }
    }

    private static let trialResults = OSAllocatedUnfairLock(initialState: [TrialKey: Bool]())

    /// How long the trial frame may take. A size the encoder takes came out in 8–19 ms on the Intel iMac.
    private static let trialTimeout: TimeInterval = 0.5

    /// Encodes one grey key frame and waits up to `trialTimeout` for it. The frame stays in the session's history; the
    /// stream's first frame is a key frame anyway.
    private static func encodesTrialFrame(_ session: VTCompressionSession, width: Int, height: Int) -> Bool {
        var pixelBuffer: CVPixelBuffer?
        let attributes = [kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary] as CFDictionary
        guard CVPixelBufferCreate(nil, width, height, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, attributes,
                                  &pixelBuffer) == kCVReturnSuccess, let pixelBuffer else { return true }
        CVPixelBufferLockBaseAddress(pixelBuffer, [])
        for plane in 0..<CVPixelBufferGetPlaneCount(pixelBuffer) {
            if let base = CVPixelBufferGetBaseAddressOfPlane(pixelBuffer, plane) {
                memset(base, 128, CVPixelBufferGetBytesPerRowOfPlane(pixelBuffer, plane) * CVPixelBufferGetHeightOfPlane(pixelBuffer, plane))
            }
        }
        CVPixelBufferUnlockBaseAddress(pixelBuffer, [])
        let produced = OSAllocatedUnfairLock(initialState: false)
        let answered = DispatchSemaphore(value: 0)
        let status = VTCompressionSessionEncodeFrame(
            session, imageBuffer: pixelBuffer, presentationTimeStamp: CMTime(value: 0, timescale: 1_000_000_000),
            duration: .invalid, frameProperties: [kVTEncodeFrameOptionKey_ForceKeyFrame: true] as CFDictionary, infoFlagsOut: nil
        ) { status, flags, sampleBuffer in
            if status == noErr, !flags.contains(.frameDropped), sampleBuffer != nil { produced.withLock { $0 = true } }
            answered.signal()
        }
        guard status == noErr, answered.wait(timeout: .now() + trialTimeout) == .success else { return false }
        return produced.withLock { $0 }
    }

    deinit {
        VTCompressionSessionInvalidate(session)
    }

    /// Encodes a frame. `completion` runs on a VideoToolbox thread with nil when the encoder dropped the frame.
    public func encode(_ pixelBuffer: CVPixelBuffer, captureTime: UInt64, forceKeyFrame: Bool,
                       completion: @escaping Completion) {
        let codec = configuration.codec
        let frameProperties = forceKeyFrame ? [kVTEncodeFrameOptionKey_ForceKeyFrame: true] as CFDictionary : nil
        let presentationTime = CMTime(value: CMTimeValue(captureTime), timescale: 1_000_000_000)
        let status = VTCompressionSessionEncodeFrame(
            session, imageBuffer: pixelBuffer, presentationTimeStamp: presentationTime, duration: .invalid,
            frameProperties: frameProperties, infoFlagsOut: nil
        ) { status, flags, sampleBuffer in
            guard status == noErr else {
                completion(.failure(VideoEncoderError.encodeFailed(status)))
                return
            }
            guard !flags.contains(.frameDropped), let sampleBuffer else {
                completion(nil)
                return
            }
            completion(Result { try Self.makeFrame(sampleBuffer, codec: codec, captureTime: captureTime) })
        }
        if status == noErr, configuration.isSoftware {
            // The software encoder keeps frames until it is told to finish them (MaxFrameDelayCount is not supported);
            // the pipeline sends a new frame only when the screen changes, so a still window would never show. The
            // frames that follow stay P-frames; one took 2–4 ms on the Intel iMac at 420x132 (G-92).
            VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: presentationTime)
        }
        if status != noErr {
            completion(.failure(VideoEncoderError.encodeFailed(status)))
        }
    }

    /// Switches to settings for a one-off high-quality frame (a still screen re-sent sharper) and back.
    /// `kVTEncodeFrameOptionKey_BaseFrameQP` would have to be set on every frame, so the rate is raised instead
    /// and the quantizer capped. Encoders that ignore a property simply keep their normal quality.
    public func setRefining(_ isRefining: Bool) {
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate,
                             value: (isRefining ? configuration.bitRate * 4 : configuration.bitRate) as CFNumber)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MaxAllowedFrameQP, value: (isRefining ? 20 : 51) as CFNumber)
    }

    /// Changes the average bit rate of a running session (network adaptation). Call from one thread at a time.
    public func setBitRate(_ bitRate: Int) {
        guard VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate, value: bitRate as CFNumber) == noErr
        else { return }
        configuration.bitRate = bitRate
    }

    /// Blocks until every submitted frame has been emitted.
    public func flush() {
        VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: .invalid)
    }

    private static func makeSession(_ configuration: Configuration) throws -> VTCompressionSession {
        var specification: [CFString: Any] = configuration.isSoftware
            ? [kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder: false]
            : [kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: true]
        if configuration.lowLatency {
            specification[kVTVideoEncoderSpecification_EnableLowLatencyRateControl] = true
        }
        let codecType = configuration.codec == .hevc ? kCMVideoCodecType_HEVC : kCMVideoCodecType_H264
        var sessionOut: VTCompressionSession?
        let status = VTCompressionSessionCreate(
            allocator: nil, width: Int32(configuration.width), height: Int32(configuration.height), codecType: codecType,
            encoderSpecification: specification as CFDictionary, imageBufferAttributes: nil, compressedDataAllocator: nil,
            outputCallback: nil, refcon: nil, compressionSessionOut: &sessionOut)
        guard status == noErr, let session = sessionOut else { throw VideoEncoderError.sessionCreationFailed(status) }

        let profile: CFString = switch configuration.codec {
        case .hevc: kVTProfileLevel_HEVC_Main_AutoLevel
        case .h264: configuration.lowLatency ? kVTProfileLevel_H264_ConstrainedHigh_AutoLevel : kVTProfileLevel_H264_High_AutoLevel
        }
        var properties: [CFString: Any] = [
            kVTCompressionPropertyKey_RealTime: true,
            kVTCompressionPropertyKey_AllowFrameReordering: false,
            kVTCompressionPropertyKey_ProfileLevel: profile,
            kVTCompressionPropertyKey_ExpectedFrameRate: configuration.frameRate,
            kVTCompressionPropertyKey_AverageBitRate: configuration.bitRate,
            // Key frames are requested explicitly (stream start, decoder recovery); avoid periodic ones.
            kVTCompressionPropertyKey_MaxKeyFrameInterval: configuration.frameRate * 3600,
            // The capture is BT.709 at limited range; without these the SPS says nothing about the colours and decoders
            // guess, BT.601 for small pictures, which turns red 255 into about 233 (W-20 / G-91). An encoder that
            // ignores them gets the VUI written by `SPSColor` in `makeFrame`.
            kVTCompressionPropertyKey_ColorPrimaries: kCVImageBufferColorPrimaries_ITU_R_709_2,
            kVTCompressionPropertyKey_TransferFunction: kCVImageBufferTransferFunction_ITU_R_709_2,
            kVTCompressionPropertyKey_YCbCrMatrix: kCVImageBufferYCbCrMatrix_ITU_R_709_2,
        ]
        if !configuration.lowLatency {
            // Not supported by the low-latency encoders (kVTPropertyNotSupportedErr).
            properties[kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality] = true
        }
        VTSessionSetProperties(session, propertyDictionary: properties as CFDictionary)
        VTCompressionSessionPrepareToEncodeFrames(session)
        return session
    }

    private static func makeFrame(_ sampleBuffer: CMSampleBuffer, codec: VideoCodec, captureTime: UInt64) throws -> EncodedFrame {
        guard let block = CMSampleBufferGetDataBuffer(sampleBuffer),
              let format = CMSampleBufferGetFormatDescription(sampleBuffer) else { throw VideoEncoderError.missingData }
        let length = CMBlockBufferGetDataLength(block)
        var data = Data(count: length)
        let status = data.withUnsafeMutableBytes { buffer in
            CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: length, destination: buffer.baseAddress!)
        }
        guard status == noErr else { throw VideoEncoderError.missingData }

        let isKeyFrame = Self.isKeyFrame(sampleBuffer)
        let (encoderSets, nalUnitHeaderLength) = Self.parameterSets(of: format, codec: codec)
        // Intel Macs' low-latency H.264 encoder takes the colour properties but writes no VUI: say BT.709 in the SPS
        // (unchanged when the encoder already wrote it; W-20 / G-91).
        let parameterSets = isKeyFrame ? SPSColor.declareBT709ParameterSets(codec: codec, encoderSets) ?? encoderSets : []
        return EncodedFrame(codec: codec, isKeyFrame: isKeyFrame, captureTime: captureTime,
                            nalUnitHeaderLength: UInt8(nalUnitHeaderLength),
                            parameterSets: parameterSets, data: data)
    }

    private static func isKeyFrame(_ sampleBuffer: CMSampleBuffer) -> Bool {
        guard let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[CFString: Any]],
              let first = attachments.first else { return true }
        return !((first[kCMSampleAttachmentKey_NotSync] as? Bool) ?? false)
    }

    private static func parameterSets(of format: CMFormatDescription, codec: VideoCodec) -> ([Data], Int32) {
        func parameterSet(_ index: Int, _ pointer: UnsafeMutablePointer<UnsafePointer<UInt8>?>?, _ size: UnsafeMutablePointer<Int>?,
                          _ count: UnsafeMutablePointer<Int>?, _ nalLength: UnsafeMutablePointer<Int32>?) -> OSStatus {
            switch codec {
            case .hevc:
                CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
                    format, parameterSetIndex: index, parameterSetPointerOut: pointer, parameterSetSizeOut: size,
                    parameterSetCountOut: count, nalUnitHeaderLengthOut: nalLength)
            case .h264:
                CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                    format, parameterSetIndex: index, parameterSetPointerOut: pointer, parameterSetSizeOut: size,
                    parameterSetCountOut: count, nalUnitHeaderLengthOut: nalLength)
            }
        }
        var count = 0
        var nalUnitHeaderLength: Int32 = 4
        guard parameterSet(0, nil, nil, &count, &nalUnitHeaderLength) == noErr else { return ([], nalUnitHeaderLength) }
        let sets = (0..<count).compactMap { index -> Data? in
            var pointer: UnsafePointer<UInt8>?
            var size = 0
            guard parameterSet(index, &pointer, &size, nil, nil) == noErr, let pointer else { return nil }
            return Data(bytes: pointer, count: size)
        }
        return (sets, nalUnitHeaderLength)
    }
}
