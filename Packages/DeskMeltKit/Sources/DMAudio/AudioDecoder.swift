@preconcurrency import AVFAudio
import DMProtocol
import Foundation

/// Turns `AudioPacket`s back into Float32 buffers for `AVAudioPlayerNode`. Not thread-safe; use it from one queue.
public final class AudioDecoder {
    public let format: AudioFormat
    /// Float32, non-interleaved; connect the player node with this format.
    public let outputFormat: AVAudioFormat
    private let opusFormat: AVAudioFormat?
    private let converter: AVAudioConverter?

    public init(format: AudioFormat) throws {
        guard let outputFormat = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: Double(format.sampleRate),
                                               channels: AVAudioChannelCount(format.channelCount), interleaved: false) else {
            throw AudioCodingError.unsupportedFormat
        }
        self.format = format
        self.outputFormat = outputFormat
        switch format.codec {
        case .opus:
            guard let opusFormat = AudioFormat.opusFormat(sampleRate: format.sampleRate, channelCount: format.channelCount,
                                                          framesPerPacket: format.framesPerPacket),
                  let converter = AVAudioConverter(from: opusFormat, to: outputFormat) else {
                throw AudioCodingError.unsupportedFormat
            }
            self.opusFormat = opusFormat
            self.converter = converter
        case .pcm16:
            opusFormat = nil
            converter = nil
        }
    }

    public func decode(_ packet: AudioPacket) throws -> AVAudioPCMBuffer {
        guard packet.codec == format.codec else { throw AudioCodingError.codecMismatch(packet.codec) }
        guard let output = AVAudioPCMBuffer(pcmFormat: outputFormat,
                                            frameCapacity: AVAudioFrameCount(max(Int(packet.frameCount), format.framesPerPacket))) else {
            throw AudioCodingError.unsupportedFormat
        }
        guard let converter, let opusFormat else {
            fillFromPCM16(packet.data, into: output)
            return output
        }
        let input = AVAudioCompressedBuffer(format: opusFormat, packetCapacity: 1, maximumPacketSize: max(packet.data.count, 1))
        packet.data.withUnsafeBytes { bytes in
            if let base = bytes.baseAddress { input.data.copyMemory(from: base, byteCount: bytes.count) }
        }
        input.byteLength = UInt32(packet.data.count)
        input.packetCount = 1
        input.packetDescriptions?.pointee = AudioStreamPacketDescription(mStartOffset: 0, mVariableFramesInPacket: 0,
                                                                         mDataByteSize: UInt32(packet.data.count))
        try convert(with: converter, input: input, into: output)
        return output
    }

    private func fillFromPCM16(_ data: Data, into output: AVAudioPCMBuffer) {
        let channels = Int(outputFormat.channelCount)
        let frames = min(data.count / 2 / channels, Int(output.frameCapacity))
        data.withUnsafeBytes { bytes in
            let samples = bytes.bindMemory(to: Int16.self)
            for channel in 0..<channels {
                let destination = output.floatChannelData![channel]
                for frame in 0..<frames {
                    destination[frame] = Float(Int16(littleEndian: samples[frame * channels + channel])) / Float(Int16.max)
                }
            }
        }
        output.frameLength = AVAudioFrameCount(frames)
    }
}
