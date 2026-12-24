@preconcurrency import AVFAudio
import DMProtocol
import Foundation
import Testing
@testable import DMAudio

/// Sine wave → AudioEncoder → AudioPacket → AudioDecoder, for both codecs.
@Suite struct AudioRoundTripTests {
    private static let sampleRate = 48_000.0
    private static let amplitude: Float = 0.5

    /// `count` frames of a 1 kHz sine wave starting at `start`, in the format the server captures.
    private func sine(start: Int, count: Int, format: AVAudioFormat) throws -> AVAudioPCMBuffer {
        let buffer = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(count)))
        buffer.frameLength = AVAudioFrameCount(count)
        for channel in 0..<Int(format.channelCount) {
            for frame in 0..<count {
                buffer.floatChannelData![channel][frame] =
                    Self.amplitude * sin(2 * .pi * 1000 * Float(start + frame) / Float(Self.sampleRate))
            }
        }
        return buffer
    }

    private func rms(_ buffers: [AVAudioPCMBuffer]) -> Float {
        var sum: Float = 0
        var count = 0
        for buffer in buffers {
            for frame in 0..<Int(buffer.frameLength) {
                let value = buffer.floatChannelData![0][frame]
                sum += value * value
                count += 1
            }
        }
        return count == 0 ? 0 : (sum / Float(count)).squareRoot()
    }

    @Test(arguments: [AudioCodecKind.opus, .pcm16], [AudioEncoder.framesPerPacket, AudioEncoder.shortFramesPerPacket])
    func roundTrip(_ codec: AudioCodecKind, framesPerPacket: Int) throws {
        let encoder = try AudioEncoder(preferred: codec, framesPerPacket: framesPerPacket)
        #expect(encoder.format.codec == codec)
        #expect(encoder.format.framesPerPacket == framesPerPacket)
        let decoder = try AudioDecoder(format: encoder.format)
        // ScreenCaptureKit hands over buffers that are not a multiple of the packet size.
        let chunk = 1024
        var packets: [AudioEncoder.Packet] = []
        for index in 0..<50 {
            let time = UInt64(index * chunk) * 1_000_000_000 / 48_000
            packets += try encoder.encode(try sine(start: index * chunk, count: chunk, format: encoder.pcmFormat), captureTime: time)
        }
        #expect(packets.count == 50 * chunk / framesPerPacket)
        #expect(packets.allSatisfy { $0.frameCount == framesPerPacket })
        // Capture times follow the samples: 20 or 10 ms per packet.
        #expect(packets[1].captureTime - packets[0].captureTime == UInt64(framesPerPacket) * 1_000_000_000 / 48_000)

        var decoded: [AVAudioPCMBuffer] = []
        for (sequence, packet) in packets.enumerated() {
            decoded.append(try decoder.decode(AudioPacket(sequence: UInt32(sequence), captureTime: packet.captureTime,
                                                          sendTime: packet.captureTime, codec: codec,
                                                          frameCount: UInt16(packet.frameCount), data: packet.data)))
        }
        let frames = decoded.reduce(0) { $0 + Int($1.frameLength) }
        // Opus may hold back its look-ahead at the start.
        #expect(frames <= packets.count * framesPerPacket)
        #expect(frames >= packets.count * framesPerPacket - 2 * AudioEncoder.framesPerPacket)
        // The sine's RMS is amplitude / √2; skip the start where Opus fades in.
        let expected = Self.amplitude / Float(2).squareRoot()
        let measured = rms(Array(decoded.dropFirst(5)))
        #expect(abs(20 * log10(measured / expected)) < 3)
        if codec == .opus {
            // 128 kbps over 20 ms is about 320 bytes; PCM would be 3840.
            #expect(packets.map(\.data.count).max()! < 1000)
        }
    }

    @Test func convertsOtherInputFormats() throws {
        let encoder = try AudioEncoder(preferred: .pcm16)
        let mono = try #require(AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48_000, channels: 1, interleaved: false))
        let packets = try encoder.encode(try sine(start: 0, count: 1920, format: mono), captureTime: 0)
        #expect(packets.count == 2)
    }
}
