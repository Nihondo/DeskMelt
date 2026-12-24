@preconcurrency import AVFAudio
import DMProtocol
import Foundation

public enum AudioCodingError: Error, Equatable {
    case unsupportedFormat
    case codecMismatch(AudioCodecKind)
    case conversionFailed(Int)
}

/// Cuts captured audio into packets of `format.framesPerPacket` samples and encodes them as Opus, or as 16-bit PCM
/// when the system cannot encode Opus. Not thread-safe; use it from one queue.
public final class AudioEncoder {
    public struct Packet: Sendable {
        public var data: Data
        public var frameCount: Int
        /// HostClock time of the packet's first sample.
        public var captureTime: UInt64
    }

    /// 20 ms at 48 kHz, one Opus frame: what ScreenCaptureKit hands over at a time.
    public static let framesPerPacket = 960
    /// 10 ms at 48 kHz, for a process tap, which hands over 5 ms at a time (S11 in the development plan).
    public static let shortFramesPerPacket = 480

    /// Format actually in use, sent to the client in `audioStarted`.
    public let format: AudioFormat
    /// Float32, non-interleaved: what packets are cut from.
    public let pcmFormat: AVAudioFormat
    private let opusFormat: AVAudioFormat?
    private let converter: AVAudioConverter?
    /// Converts input in another format (sample rate, channels, layout) to `pcmFormat`.
    private var inputConverter: AVAudioConverter?
    private let pending: AVAudioPCMBuffer
    /// Time of the first sample in `pending`.
    private var pendingStartTime: UInt64 = 0

    public init(preferred: AudioCodecKind = .opus, sampleRate: Int = 48_000, channelCount: Int = 2, bitRate: Int = 128_000,
                framesPerPacket: Int = AudioEncoder.framesPerPacket) throws {
        guard let pcmFormat = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: Double(sampleRate),
                                            channels: AVAudioChannelCount(channelCount), interleaved: false),
              let pending = AVAudioPCMBuffer(pcmFormat: pcmFormat, frameCapacity: AVAudioFrameCount(framesPerPacket)) else {
            throw AudioCodingError.unsupportedFormat
        }
        self.pcmFormat = pcmFormat
        self.pending = pending
        var opusFormat: AVAudioFormat?
        var converter: AVAudioConverter?
        if preferred == .opus,
           let format = AudioFormat.opusFormat(sampleRate: sampleRate, channelCount: channelCount, framesPerPacket: framesPerPacket),
           let opus = AVAudioConverter(from: pcmFormat, to: format) {
            opus.bitRate = bitRate
            opusFormat = format
            converter = opus
        }
        self.opusFormat = opusFormat
        self.converter = converter
        format = AudioFormat(codec: converter == nil ? .pcm16 : .opus, sampleRate: sampleRate, channelCount: channelCount,
                             framesPerPacket: framesPerPacket)
    }

    /// Adds captured samples; returns the packets that became complete.
    public func encode(_ buffer: AVAudioPCMBuffer, captureTime: UInt64) throws -> [Packet] {
        let input = try convertedInput(buffer)
        var packets: [Packet] = []
        var offset = 0
        let total = Int(input.frameLength)
        while offset < total {
            if pending.frameLength == 0 {
                pendingStartTime = captureTime + UInt64(offset) * 1_000_000_000 / UInt64(format.sampleRate)
            }
            let count = min(total - offset, format.framesPerPacket - Int(pending.frameLength))
            for channel in 0..<Int(pcmFormat.channelCount) {
                let source = input.floatChannelData![channel] + offset
                let destination = pending.floatChannelData![channel] + Int(pending.frameLength)
                destination.update(from: source, count: count)
            }
            pending.frameLength += AVAudioFrameCount(count)
            offset += count
            if Int(pending.frameLength) == format.framesPerPacket {
                if let data = try encodePending() {
                    packets.append(Packet(data: data, frameCount: format.framesPerPacket, captureTime: pendingStartTime))
                }
                pending.frameLength = 0
            }
        }
        return packets
    }

    private func convertedInput(_ buffer: AVAudioPCMBuffer) throws -> AVAudioPCMBuffer {
        guard buffer.format != pcmFormat else { return buffer }
        if inputConverter?.inputFormat != buffer.format {
            inputConverter = AVAudioConverter(from: buffer.format, to: pcmFormat)
        }
        guard let inputConverter else { throw AudioCodingError.unsupportedFormat }
        let capacity = AVAudioFrameCount(Double(buffer.frameLength) * pcmFormat.sampleRate / buffer.format.sampleRate) + 16
        guard let output = AVAudioPCMBuffer(pcmFormat: pcmFormat, frameCapacity: capacity) else {
            throw AudioCodingError.unsupportedFormat
        }
        try convert(with: inputConverter, input: buffer, into: output)
        return output
    }

    private func encodePending() throws -> Data? {
        guard let converter, let opusFormat else { return pcm16(pending) }
        let output = AVAudioCompressedBuffer(format: opusFormat, packetCapacity: 1,
                                             maximumPacketSize: max(converter.maximumOutputPacketSize, 4000))
        try convert(with: converter, input: pending, into: output)
        guard output.packetCount > 0 else { return nil }
        return Data(bytes: output.data, count: Int(output.byteLength))
    }

    /// Interleaved, little-endian signed 16-bit samples.
    private func pcm16(_ buffer: AVAudioPCMBuffer) -> Data {
        let channels = Int(buffer.format.channelCount)
        let frames = Int(buffer.frameLength)
        var samples = [Int16](repeating: 0, count: frames * channels)
        for channel in 0..<channels {
            let source = buffer.floatChannelData![channel]
            for frame in 0..<frames {
                samples[frame * channels + channel] = Int16(max(-1, min(1, source[frame])) * Float(Int16.max)).littleEndian
            }
        }
        return samples.withUnsafeBytes { Data($0) }
    }
}

/// Runs a converter on one input buffer. The converter keeps its state between calls (Opus needs it).
func convert(with converter: AVAudioConverter, input: AVAudioBuffer, into output: AVAudioBuffer) throws {
    nonisolated(unsafe) var isSupplied = false
    var error: NSError?
    let status = converter.convert(to: output, error: &error) { _, inputStatus in
        if isSupplied {
            inputStatus.pointee = .noDataNow
            return nil
        }
        isSupplied = true
        inputStatus.pointee = .haveData
        return input
    }
    if status == .error {
        throw AudioCodingError.conversionFailed(error?.code ?? 0)
    }
}

extension AudioFormat {
    static func opusFormat(sampleRate: Int, channelCount: Int, framesPerPacket: Int) -> AVAudioFormat? {
        var description = AudioStreamBasicDescription(
            mSampleRate: Double(sampleRate), mFormatID: kAudioFormatOpus, mFormatFlags: 0, mBytesPerPacket: 0,
            mFramesPerPacket: UInt32(framesPerPacket), mBytesPerFrame: 0,
            mChannelsPerFrame: UInt32(channelCount), mBitsPerChannel: 0, mReserved: 0)
        return AVAudioFormat(streamDescription: &description)
    }
}
