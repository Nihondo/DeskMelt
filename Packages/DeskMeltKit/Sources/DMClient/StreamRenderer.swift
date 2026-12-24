@preconcurrency import AVFoundation
import DMProtocol
import DMTransport
import DMVideo
import Foundation
import os
import Synchronization

/// Statistics shown in the overlay of a remote window.
public struct StreamStats: Sendable, Equatable {
    public var framesPerSecond: Double
    public var megabitsPerSecond: Double
    /// Capture on the server → enqueue on the client, in milliseconds. Nil until the clocks are synchronised.
    public var latencyMilliseconds: Double?
    public var pixelWidth: Int
    public var pixelHeight: Int

    public init(framesPerSecond: Double, megabitsPerSecond: Double, latencyMilliseconds: Double?, pixelWidth: Int, pixelHeight: Int) {
        self.framesPerSecond = framesPerSecond
        self.megabitsPerSecond = megabitsPerSecond
        self.latencyMilliseconds = latencyMilliseconds
        self.pixelWidth = pixelWidth
        self.pixelHeight = pixelHeight
    }
}

/// Feeds one stream's packets to its display layer. Runs on the connection queue.
final class StreamRenderer: @unchecked Sendable {
    private static let statsInterval: UInt64 = 500_000_000
    /// Only trouble is logged (W-73: pictures that stay broken); nothing while video flows. Packets carry no content
    /// that is logged. notice, not info: info lines are not kept on disk.
    private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "video")

    let streamID: UInt32
    private let renderer: AVSampleBufferVideoRenderer
    /// `RemoteWindowSession.showsVideoAfterWindowChanges`: control messages reach the main queue in the order they
    /// arrived, so pictures sent there come after the window changes sent before them.
    private let showsOnMainQueue: Bool
    private let decoder = VideoDecoder()
    private let requestKeyFrame: @Sendable () -> Void
    private let publishStats: @Sendable (StreamStats) -> Void
    /// When the decoder starts over and a key frame is asked for: the Rust clients' policy (G-75 2-5).
    private var recovery = StreamRecovery()

    private var statsStart = HostClock.now()
    private var statsFrames = 0
    private var statsBytes = 0
    private var latencySum = 0.0
    private var latencyCount = 0

    /// A flush is queued on the main queue and has not run yet.
    private let flushPending = OSAllocatedUnfairLock(initialState: false)

    init(streamID: UInt32, renderer: AVSampleBufferVideoRenderer, showsOnMainQueue: Bool = false,
         requestKeyFrame: @escaping @Sendable () -> Void, publishStats: @escaping @Sendable (StreamStats) -> Void) {
        self.streamID = streamID
        self.renderer = renderer
        self.showsOnMainQueue = showsOnMainQueue
        self.requestKeyFrame = requestKeyFrame
        self.publishStats = publishStats
    }

    func handle(_ packet: VideoPacket, clockOffset: Int64?) {
        let now = HostClock.now()
        // On the main queue the renderer reports its failure until the flush queued there has run: a second flush queued
        // meanwhile would land after the key frame enqueued since and wipe it (review R10, 2026-11-30). The flag is read
        // first: a status read before the flush ran and a flag read after it would still queue a second one (review R7).
        if !flushPending.withLock({ $0 }), renderer.status == .failed || renderer.requiresFlushToResumeDecoding {
            let failed = renderer.status == .failed
            let reason = renderer.error.map { String(describing: $0) } ?? "-"
            Self.logger.notice("stream=\(self.streamID) renderer needs a flush: failed=\(failed) error=\(reason, privacy: .public) key=\(packet.isKeyFrame)")
            flushPending.withLock { $0 = true }
            let pending = flushPending
            show { renderer in
                renderer.flush()
                pending.withLock { $0 = false }
            }
            decoder.reset()
            // What the renderer held is gone: start over from the next key frame.
            ask(recovery.decodingFailed(now: now))
        }
        let decision = recovery.packet(frameSequence: packet.frameSequence, isKeyFrame: packet.isKeyFrame, now: now)
        if decision.resetsDecoder {
            Self.logger.notice("stream=\(self.streamID) sequence gap before \(packet.frameSequence)")
            decoder.reset()
        }
        ask(decision.requestsKeyFrame)
        // A delta frame before a key frame was decoded would reference a frame that never arrived.
        guard decision.decodes else { return }
        do {
            let sampleBuffer = try decoder.sampleBuffer(for: packet)
            show { $0.enqueue(sampleBuffer) }
            if packet.isKeyFrame { recovery.decodedKeyFrame() }
        } catch {
            Self.logger.notice("stream=\(self.streamID) cannot decode: \(String(describing: error), privacy: .public) key=\(packet.isKeyFrame)")
            ask(recovery.unreadable(now: now))
            return
        }

        statsFrames += 1
        statsBytes += packet.data.count
        if let offset = clockOffset {
            latencySum += Double(Int64(now) - (Int64(packet.captureTime) - offset)) / 1_000_000
            latencyCount += 1
        }
        if now - statsStart >= Self.statsInterval {
            publish(now: now)
        }
    }

    /// Runs `body` with the renderer here, or in order on the main queue.
    private func show(_ body: @escaping (AVSampleBufferVideoRenderer) -> Void) {
        guard showsOnMainQueue else { return body(renderer) }
        nonisolated(unsafe) let (renderer, body) = (renderer, body)
        DispatchQueue.main.async { body(renderer) }
    }

    /// Asks the server for a key frame when the recovery says one is due, with its reason in the log.
    private func ask(_ reason: String?) {
        guard let reason else { return }
        Self.logger.notice("stream=\(self.streamID) asks for a key frame: \(reason, privacy: .public)")
        requestKeyFrame()
    }

    private func publish(now: UInt64) {
        let seconds = Double(now - statsStart) / 1_000_000_000
        let dimensions = decoder.dimensions
        publishStats(StreamStats(
            framesPerSecond: Double(statsFrames) / seconds,
            megabitsPerSecond: Double(statsBytes * 8) / seconds / 1_000_000,
            latencyMilliseconds: latencyCount > 0 ? latencySum / Double(latencyCount) : nil,
            pixelWidth: Int(dimensions?.width ?? 0), pixelHeight: Int(dimensions?.height ?? 0)))
        statsStart = now
        statsFrames = 0
        statsBytes = 0
        latencySum = 0
        latencyCount = 0
    }
}

/// Routes incoming video packets to their renderer without leaving the connection queue, and acknowledges each one
/// (also those without a renderer yet): the server limits unacknowledged frames and measures queueing from the acks.
final class VideoRouter: Sendable {
    private let renderers = Mutex<[UInt32: StreamRenderer]>([:])
    private let clockOffset = Mutex<Int64?>(nil)

    func handle(_ packet: VideoPacket, acknowledge: (ControlMessage) -> Void) {
        let renderer = renderers.withLock { $0[packet.streamID] }
        renderer?.handle(packet, clockOffset: clockOffset.withLock { $0 })
        acknowledge(.frameAck(streamID: packet.streamID, frameSequence: packet.frameSequence))
    }

    func attach(_ renderer: StreamRenderer) {
        renderers.withLock { $0[renderer.streamID] = renderer }
    }

    func detach(_ streamID: UInt32) {
        _ = renderers.withLock { $0.removeValue(forKey: streamID) }
    }

    func detachAll() {
        renderers.withLock { $0.removeAll() }
    }

    func setClockOffset(_ offset: Int64?) {
        clockOffset.withLock { $0 = offset }
    }
}
