@preconcurrency import CoreMedia
@preconcurrency import CoreVideo
import DMProtocol
import Foundation
import Synchronization
import Testing
@preconcurrency import VideoToolbox
@testable import DMVideo

/// Encoder → VideoPacket → VideoDecoder → VTDecompressionSession, for both codecs.
@Suite struct VideoRoundTripTests {
    private static let width = 640
    private static let height = 400

    private func makePixelBuffer(shade: UInt8) throws -> CVPixelBuffer {
        var buffer: CVPixelBuffer?
        let attributes = [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary
        CVPixelBufferCreate(nil, Self.width, Self.height, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, attributes, &buffer)
        let pixelBuffer = try #require(buffer)
        CVPixelBufferLockBaseAddress(pixelBuffer, [])
        for plane in 0..<2 {
            let base = CVPixelBufferGetBaseAddressOfPlane(pixelBuffer, plane)!
            let bytes = CVPixelBufferGetBytesPerRowOfPlane(pixelBuffer, plane) * CVPixelBufferGetHeightOfPlane(pixelBuffer, plane)
            memset(base, plane == 0 ? Int32(shade) : 128, bytes)
        }
        CVPixelBufferUnlockBaseAddress(pixelBuffer, [])
        return pixelBuffer
    }

    private func encode(codec: VideoCodec, lowLatency: Bool, isSoftware: Bool = false) throws
        -> (VideoEncoder.Configuration, [EncodedFrame]) {
        let encoder = try VideoEncoder(configuration: .init(codec: codec, lowLatency: lowLatency, width: Self.width,
                                                            height: Self.height, frameRate: 60, isSoftware: isSoftware))
        let frames = Mutex<[EncodedFrame]>([])
        for index in 0..<3 {
            encoder.encode(try makePixelBuffer(shade: UInt8(40 + index * 60)), captureTime: UInt64(index) * 16_666_667,
                           forceKeyFrame: index == 0) { result in
                if case .success(let frame) = result { frames.withLock { $0.append(frame) } }
            }
        }
        encoder.flush()
        return (encoder.configuration, frames.withLock { $0 })
    }

    @Test(arguments: [VideoCodec.hevc, .h264], [false, true])
    func roundTrip(codec: VideoCodec, lowLatency: Bool) throws {
        try checkRoundTrip(codec: codec, lowLatency: lowLatency, isSoftware: false)
    }

    /// The software encoder an Intel Mac falls back to for sizes its hardware drops (G-92).
    @Test(arguments: [VideoCodec.hevc, .h264])
    func softwareRoundTrip(codec: VideoCodec) throws {
        try checkRoundTrip(codec: codec, lowLatency: true, isSoftware: true)
    }

    /// A still window sends one frame: the software encoder must not keep it waiting for the next (G-92).
    @Test func softwareEncoderPutsOutEachFrameWithoutAFlush() throws {
        let encoder = try VideoEncoder(configuration: .init(codec: .h264, lowLatency: false, width: Self.width,
                                                            height: Self.height, frameRate: 60, isSoftware: true))
        let frames = Mutex<[EncodedFrame]>([])
        for index in 0..<2 {
            encoder.encode(try makePixelBuffer(shade: UInt8(40 + index * 60)), captureTime: UInt64(index) * 16_666_667,
                           forceKeyFrame: index == 0) { result in
                if case .success(let frame) = result { frames.withLock { $0.append(frame) } }
            }
            #expect(frames.withLock { $0.count } == index + 1)
        }
        #expect(frames.withLock { $0.map(\.isKeyFrame) } == [true, false])
    }

    @Test func candidatesGoFromLowLatencyHardwareToSoftware() {
        let requested = VideoEncoder.Configuration(codec: .h264, lowLatency: true, width: 420, height: 132, frameRate: 60)
        #expect(VideoEncoder.candidates(for: requested).map { [$0.lowLatency, $0.isSoftware] }
            == [[true, false], [false, false], [false, true]])
        var ordinary = requested
        ordinary.lowLatency = false
        #expect(VideoEncoder.candidates(for: ordinary).map(\.isSoftware) == [false, true])
        let software = VideoEncoder.Configuration(codec: .h264, lowLatency: true, width: 420, height: 132, frameRate: 60,
                                                  isSoftware: true)
        #expect(VideoEncoder.candidates(for: software) == [software])
        #expect(!software.lowLatency)
    }

    private func checkRoundTrip(codec: VideoCodec, lowLatency: Bool, isSoftware: Bool) throws {
        let (configuration, frames) = try encode(codec: codec, lowLatency: lowLatency, isSoftware: isSoftware)
        #expect(configuration.codec == codec)
        #expect(configuration.isSoftware == isSoftware)
        #expect(frames.count == 3)
        #expect(frames.first?.isKeyFrame == true)
        #expect(frames.first?.parameterSets.count == (codec == .hevc ? 3 : 2))
        #expect(frames.dropFirst().allSatisfy { !$0.isKeyFrame && $0.parameterSets.isEmpty })

        let decoder = VideoDecoder()
        let deltaFirst = VideoPacket(streamID: 1, frameSequence: 2, frame: frames[1])
        #expect(throws: VideoDecoderError.missingFormat) { try decoder.sampleBuffer(for: deltaFirst) }

        let decompressedCount = Mutex(0)
        var session: VTDecompressionSession?
        for (index, frame) in frames.enumerated() {
            let packet = VideoPacket(streamID: 1, frameSequence: UInt32(index + 1), frame: frame)
            let sampleBuffer = try decoder.sampleBuffer(for: packet)
            let format = try #require(CMSampleBufferGetFormatDescription(sampleBuffer))
            if session == nil {
                // Read from the SPS's VUI: the encoder says BT.709 (W-20 / G-91).
                for (key, value) in [(kCMFormatDescriptionExtension_ColorPrimaries, kCVImageBufferColorPrimaries_ITU_R_709_2),
                                     (kCMFormatDescriptionExtension_TransferFunction, kCVImageBufferTransferFunction_ITU_R_709_2),
                                     (kCMFormatDescriptionExtension_YCbCrMatrix, kCVImageBufferYCbCrMatrix_ITU_R_709_2)] {
                    #expect(CMFormatDescriptionGetExtension(format, extensionKey: key) as? String == value as String, "\(key)")
                }
                VTDecompressionSessionCreate(allocator: nil, formatDescription: format, decoderSpecification: nil,
                                             imageBufferAttributes: nil, outputCallback: nil, decompressionSessionOut: &session)
            }
            let decompression = try #require(session)
            VTDecompressionSessionDecodeFrame(decompression, sampleBuffer: sampleBuffer, flags: [], infoFlagsOut: nil) {
                status, _, imageBuffer, _, _ in
                if status == noErr, imageBuffer != nil { decompressedCount.withLock { $0 += 1 } }
            }
        }
        let decompression = try #require(session)
        VTDecompressionSessionWaitForAsynchronousFrames(decompression)
        VTDecompressionSessionInvalidate(decompression)

        let dimensions = try #require(decoder.dimensions)
        #expect(Int(dimensions.width) == Self.width)
        #expect(Int(dimensions.height) == Self.height)
        #expect(decompressedCount.withLock { $0 } == 3)
    }

    @Test func recommendedBitRateIsClamped() {
        #expect(VideoEncoder.Configuration.recommendedBitRate(codec: .hevc, width: 3200, height: 2000, frameRate: 60) == 23_040_000)
        #expect(VideoEncoder.Configuration.recommendedBitRate(codec: .h264, width: 1600, height: 1000, frameRate: 60) == 9_600_000)
        #expect(VideoEncoder.Configuration.recommendedBitRate(codec: .h264, width: 320, height: 200, frameRate: 30) == 4_000_000)
        #expect(VideoEncoder.Configuration.recommendedBitRate(codec: .h264, width: 6000, height: 4000, frameRate: 60) == 40_000_000)
    }
}
