@preconcurrency import AVFAudio
import DMAudio
import DMLocalization
import DMProtocol
import DMTransport
import Foundation
import os

/// Capture → encode → send for the sound one client hears. The apps of the open windows come from ScreenCaptureKit
/// in 20 ms packets; the whole Mac from a process tap (`SystemAudioTap`) in 10 ms packets, falling back to
/// ScreenCaptureKit when the tap cannot be made. A change of packet length is announced with a new `audioStarted`.
/// State is confined to `queue`, which is also the capture queue.
final class AudioPipeline: @unchecked Sendable {
    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "audio")

    private let queue = DispatchQueue(label: "DeskMelt.audio", qos: .userInteractive)
    private let send: @Sendable (WireMessage) -> Void
    private var encoder: AudioEncoder
    private var capture: AudioCaptureSession?
    private var systemTap: SystemAudioTap?
    private var sequence: UInt32 = 0
    private var hasAnnounced = false

    init(send: @escaping @Sendable (WireMessage) -> Void) throws {
        self.send = send
        encoder = try AudioEncoder()
        Self.logger.info("audio encoder: \(self.encoder.format.codec.rawValue, privacy: .public)")
        capture = AudioCaptureSession(
            queue: queue,
            sampleHandler: { [weak self] buffer, captureTime in self?.handle(buffer, captureTime: captureTime) },
            stopHandler: { [weak self] error in self?.end(reason: error.clientDescription) })
        systemTap = SystemAudioTap(queue: queue) { [weak self] buffer, captureTime in
            self?.handle(buffer, captureTime: captureTime)
        }
    }

    /// `nil`: nothing to hear (no windows open).
    func setTarget(_ target: AudioCaptureSession.Target?) {
        queue.async { [self] in
            if target == .entireMac, let systemTap, systemTap.start() {
                capture?.stop()
                useEncoder(framesPerPacket: AudioEncoder.shortFramesPerPacket)
                return
            }
            systemTap?.stop()
            guard let target else {
                capture?.stop()
                return
            }
            useEncoder(framesPerPacket: AudioEncoder.framesPerPacket)
            capture?.setTarget(target)
        }
    }

    func stop() {
        queue.async { [self] in
            capture?.stop()
            capture = nil
            systemTap?.stop()
            systemTap = nil
        }
    }

    /// Packets as long as the source hands over at a time; the client is told again when it changes.
    private func useEncoder(framesPerPacket: Int) {
        guard encoder.format.framesPerPacket != framesPerPacket else { return }
        do {
            encoder = try AudioEncoder(framesPerPacket: framesPerPacket)
            hasAnnounced = false
        } catch {
            Self.logger.error("audio encoder for \(framesPerPacket, privacy: .public) frames: \(String(describing: error), privacy: .public)")
        }
    }

    private func handle(_ buffer: AVAudioPCMBuffer, captureTime: UInt64) {
        if !hasAnnounced {
            hasAnnounced = true
            send(.control(.audioStarted(encoder.format)))
        }
        do {
            for packet in try encoder.encode(buffer, captureTime: captureTime) {
                send(.audio(AudioPacket(sequence: sequence, captureTime: packet.captureTime, sendTime: HostClock.now(),
                                        codec: encoder.format.codec, frameCount: UInt16(packet.frameCount), data: packet.data)))
                sequence &+= 1
            }
        } catch {
            Self.logger.error("audio encoding failed: \(String(describing: error), privacy: .public)")
        }
    }

    /// The next `setTarget` (a window opened or closed, or the client changed the mode) tries again.
    private func end(reason: String) {
        Self.logger.error("audio capture stopped: \(reason, privacy: .public)")
        capture?.stop()
        hasAnnounced = false
        send(.control(.audioEnded(reason: L10n.text("Remote sound stopped: \(reason)"))))
    }
}
