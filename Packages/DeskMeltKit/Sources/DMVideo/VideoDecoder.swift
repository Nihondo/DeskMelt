@preconcurrency import CoreMedia
import DMProtocol
import Foundation

public enum VideoDecoderError: Error, Equatable {
    /// A delta frame arrived before any key frame; the client should request one.
    case missingFormat
    case invalidParameterSets(OSStatus)
    case sampleCreationFailed(OSStatus)
}

/// Turns `VideoPacket`s into `CMSampleBuffer`s for `AVSampleBufferDisplayLayer`, which does the actual decoding.
/// Not thread-safe; use it from one queue.
public final class VideoDecoder {
    private var formatDescription: CMVideoFormatDescription?
    private var parameterSets: [Data] = []
    private var codec: VideoCodec?

    public init() {}

    /// Pixel size of the stream, known after the first key frame.
    public var dimensions: CMVideoDimensions? {
        formatDescription.map(CMVideoFormatDescriptionGetDimensions)
    }

    public func sampleBuffer(for packet: VideoPacket) throws -> CMSampleBuffer {
        if packet.isKeyFrame, !packet.parameterSets.isEmpty,
           packet.parameterSets != parameterSets || packet.codec != codec {
            formatDescription = try Self.makeFormatDescription(packet)
            parameterSets = packet.parameterSets
            codec = packet.codec
        }
        guard let formatDescription, packet.codec == codec else { throw VideoDecoderError.missingFormat }
        return try Self.makeSampleBuffer(packet, formatDescription: formatDescription)
    }

    /// Forgets the current format so that the next delta frame fails until a key frame arrives.
    public func reset() {
        formatDescription = nil
        parameterSets = []
        codec = nil
    }

    private static func makeFormatDescription(_ packet: VideoPacket) throws -> CMVideoFormatDescription {
        let sets = packet.parameterSets
        let copies = sets.map { set -> UnsafeMutablePointer<UInt8> in
            let pointer = UnsafeMutablePointer<UInt8>.allocate(capacity: max(set.count, 1))
            set.copyBytes(to: pointer, count: set.count)
            return pointer
        }
        defer { copies.forEach { $0.deallocate() } }
        let pointers = copies.map { UnsafePointer($0) }
        let sizes = sets.map(\.count)
        let nalLength = Int32(packet.nalUnitHeaderLength)

        var description: CMFormatDescription?
        let status = switch packet.codec {
        case .hevc:
            CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                allocator: nil, parameterSetCount: sets.count, parameterSetPointers: pointers, parameterSetSizes: sizes,
                nalUnitHeaderLength: nalLength, extensions: nil, formatDescriptionOut: &description)
        case .h264:
            CMVideoFormatDescriptionCreateFromH264ParameterSets(
                allocator: nil, parameterSetCount: sets.count, parameterSetPointers: pointers, parameterSetSizes: sizes,
                nalUnitHeaderLength: nalLength, formatDescriptionOut: &description)
        }
        guard status == noErr, let description else { throw VideoDecoderError.invalidParameterSets(status) }
        return description
    }

    private static func makeSampleBuffer(_ packet: VideoPacket, formatDescription: CMVideoFormatDescription) throws -> CMSampleBuffer {
        let length = packet.data.count
        var block: CMBlockBuffer?
        var status = CMBlockBufferCreateWithMemoryBlock(
            allocator: nil, memoryBlock: nil, blockLength: length, blockAllocator: nil, customBlockSource: nil,
            offsetToData: 0, dataLength: length, flags: kCMBlockBufferAssureMemoryNowFlag, blockBufferOut: &block)
        guard status == noErr, let block else { throw VideoDecoderError.sampleCreationFailed(status) }
        status = packet.data.withUnsafeBytes { bytes in
            CMBlockBufferReplaceDataBytes(with: bytes.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: length)
        }
        guard status == noErr else { throw VideoDecoderError.sampleCreationFailed(status) }

        var sampleBuffer: CMSampleBuffer?
        var sampleSize = length
        status = CMSampleBufferCreateReady(
            allocator: nil, dataBuffer: block, formatDescription: formatDescription, sampleCount: 1,
            sampleTimingEntryCount: 0, sampleTimingArray: nil, sampleSizeEntryCount: 1, sampleSizeArray: &sampleSize,
            sampleBufferOut: &sampleBuffer)
        guard status == noErr, let sampleBuffer else { throw VideoDecoderError.sampleCreationFailed(status) }

        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: true),
           CFArrayGetCount(attachments) > 0 {
            let dictionary = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
            CFDictionarySetValue(dictionary, Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                                 Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
            if !packet.isKeyFrame {
                CFDictionarySetValue(dictionary, Unmanaged.passUnretained(kCMSampleAttachmentKey_NotSync).toOpaque(),
                                     Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
            }
        }
        return sampleBuffer
    }
}
