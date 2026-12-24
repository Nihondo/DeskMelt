@preconcurrency import AVFAudio
#if os(macOS)
import AudioToolbox
#endif
import DMAudio
import DMProtocol
import DMTransport
import Foundation
import os
import Synchronization

/// The client's one audio engine; the player of every connected server is mixed into its main mixer.
/// The engine runs only while some server plays, so DeskMelt does not hold the output device otherwise.
final class AudioOutput: @unchecked Sendable {
    static let shared = AudioOutput()
    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltClient", category: "audio")
    /// A short IO cycle, so that rendered sound reaches the device sooner (the usual one is 512 frames, about 11 ms).
    /// The system may choose another; the overlay's output figure shows what it is.
    private static let ioBufferDuration: TimeInterval = 0.005

    private let queue = DispatchQueue(label: "DeskMelt.audioOutput")
    private let engine = AVAudioEngine()
    /// Called after the engine restarted (output device changed); players start filling again.
    private var restartHandlers: [ObjectIdentifier: @Sendable () -> Void] = [:]

    private init() {
        #if os(iOS)
        // iOS mixes app audio through the session; play even with the silent switch on, like a media app.
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .default, options: [.mixWithOthers])
        try? AVAudioSession.sharedInstance().setPreferredIOBufferDuration(Self.ioBufferDuration)
        try? AVAudioSession.sharedInstance().setActive(true)
        #endif
        NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil) {
            [weak self] _ in self?.restart()
        }
        #if os(iOS)
        // A call or Siri interrupts the session and stops the engine; it does not start again by itself.
        NotificationCenter.default.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: nil) {
            [weak self] notification in
            let type = (notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt).flatMap(AVAudioSession.InterruptionType.init)
            if type == .ended { self?.restart() }
        }
        #endif
    }

    /// Starts the engine again if the system stopped it (iOS stops it in the background and on interruptions).
    /// A player node must not be played while the engine is stopped: `play()` raises an exception
    /// ("player did not see an IO cycle"), which crashed the iPad app when it came back from the background.
    func ensureRunning() -> Bool {
        queue.sync {
            if !engine.isRunning { startEngine() }
            return engine.isRunning
        }
    }

    private func startEngine() {
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setActive(true)
        #endif
        setIOBufferSize()
        try? engine.start()
    }

    /// The Mac's output device keeps an IO buffer size per process; DeskMelt's does not change other apps'.
    private func setIOBufferSize() {
        #if os(macOS)
        guard let unit = engine.outputNode.audioUnit else { return }
        let sampleRate = engine.outputNode.outputFormat(forBus: 0).sampleRate
        var frames = UInt32(max(64, (sampleRate > 0 ? sampleRate : 48_000) * Self.ioBufferDuration))
        let status = AudioUnitSetProperty(unit, kAudioDevicePropertyBufferFrameSize, kAudioUnitScope_Global, 0, &frames,
                                          UInt32(MemoryLayout<UInt32>.size))
        if status != noErr { Self.logger.notice("cannot set the output buffer to \(frames) frames: \(status)") }
        #endif
    }

    func attach(_ node: AVAudioPlayerNode, format: AVAudioFormat, onRestart: @escaping @Sendable () -> Void) throws {
        try queue.sync {
            engine.attach(node)
            engine.connect(node, to: engine.mainMixerNode, format: format)
            restartHandlers[ObjectIdentifier(node)] = onRestart
            if !engine.isRunning {
                #if os(iOS)
                try? AVAudioSession.sharedInstance().setActive(true)
                #endif
                setIOBufferSize()
                try engine.start()
            }
        }
    }

    /// Time from the engine rendering a sample until it is heard (large for Bluetooth headphones).
    var outputLatency: TimeInterval {
        queue.sync { engine.outputNode.presentationLatency }
    }

    func detach(_ node: AVAudioPlayerNode) {
        queue.sync {
            engine.detach(node)
            restartHandlers.removeValue(forKey: ObjectIdentifier(node))
            if restartHandlers.isEmpty { engine.stop() }
        }
    }

    private func restart() {
        queue.async { [self] in
            guard !restartHandlers.isEmpty else { return }
            startEngine()
            restartHandlers.values.forEach { $0() }
        }
    }
}

/// Plays one server's sound. Packets are decoded and scheduled on a player node; `AudioJitterPolicy` decides when
/// playback starts and which packets are dropped so the delay stays bounded. State is confined to `queue`.
final class HostAudioPlayer: @unchecked Sendable {
    struct Stats: Sendable {
        var codec: AudioCodecKind
        var kilobitsPerSecond: Double
        var bufferMilliseconds: Double
        var outputMilliseconds: Double
        /// From the capture of a packet's first sample until the server sent it: ScreenCaptureKit, the 20 ms a packet
        /// collects and encoding.
        var serverMilliseconds: Double
        /// From the server sending a packet until it arrives here: the connection's queue (behind video) and the
        /// network. Nil until the server's clock offset is known.
        var networkMilliseconds: Double?
        /// The longest pause between two packets in the last second, as the server sent them and as they arrived here
        /// (20 ms when steady). A pause only on arrival was made on the way.
        var maxSendGapMilliseconds: Double
        var maxArrivalGapMilliseconds: Double
        /// What `AudioJitterPolicy` keeps queued when a packet arrives.
        var marginMilliseconds: Double
        var droppedPackets: Int
        var underruns: Int
    }

    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltClient", category: "audio")
    private static let statsInterval: TimeInterval = 1

    private let queue = DispatchQueue(label: "DeskMelt.audioPlayer", qos: .userInteractive)
    private var decoder: AudioDecoder?
    private var node: AVAudioPlayerNode?
    private var policy = AudioJitterPolicy()
    /// Frames scheduled on the node and not yet rendered, from the completions: tells when the node ran dry.
    private var queuedFrames = 0
    /// Where the scheduled sound ends on the node's timeline. What is queued is measured from the playback position:
    /// completions come only once a whole packet has been rendered, so they made the queue look up to a packet
    /// (20 ms) longer than it was, in 20 ms steps.
    private var scheduledEnd: AVAudioFramePosition = 0
    /// The last playback position known; the node has none while it is paused.
    private var playbackPosition: AVAudioFramePosition = 0
    /// Completions of buffers scheduled before the node was stopped or replaced are ignored.
    private var generation = 0
    private var statsStart = Date()
    private var statsBytes = 0
    private var serverSum = 0.0
    private var timedPackets = 0
    private var networkSum = 0.0
    private var networkCount = 0
    private var lastSendTime: UInt64?
    private var lastArrival: UInt64?
    private var maxSendGap: UInt64 = 0
    private var maxArrivalGap: UInt64 = 0
    private let clockOffset = Mutex<Int64?>(nil)
    private let latestStats = Mutex<Stats?>(nil)

    /// Nil while nothing is being played. Safe from any thread.
    var stats: Stats? { latestStats.withLock { $0 } }

    /// The server's clock minus this one's (`ClockOffsetEstimator`), for the network delay. Safe from any thread.
    func setClockOffset(_ offset: Int64?) {
        clockOffset.withLock { $0 = offset }
    }

    func start(_ format: AudioFormat) {
        queue.async { [self] in
            tearDown()
            // Packets may now be of another length (20 ms from ScreenCaptureKit, 10 ms from a process tap).
            policy = AudioJitterPolicy()
            do {
                let decoder = try AudioDecoder(format: format)
                let node = AVAudioPlayerNode()
                try AudioOutput.shared.attach(node, format: decoder.outputFormat) { [weak self] in
                    guard let self else { return }
                    queue.async { self.flush() }
                }
                self.decoder = decoder
                self.node = node
                statsStart = Date()
            } catch {
                Self.logger.error("cannot play remote sound: \(String(describing: error), privacy: .public)")
            }
        }
    }

    func handle(_ packet: AudioPacket) {
        queue.async { [self] in
            guard let decoder, let node else { return }
            statsBytes += packet.data.count
            let now = HostClock.now()
            let sincePrevious = lastArrival.map { Double(now - $0) / 1_000_000_000 } ?? .infinity
            record(packet, arrivedAt: now)
            publishStatsIfDue()
            guard let buffer = try? decoder.decode(packet), buffer.frameLength > 0 else { return }
            switch policy.decide(queuedSeconds: queuedSeconds(),
                                 packetSeconds: Double(buffer.frameLength) / buffer.format.sampleRate, sincePrevious: sincePrevious) {
            case .drop:
                break
            case .schedule:
                schedule(buffer, on: node)
            case .scheduleAndStart:
                guard AudioOutput.shared.ensureRunning() else {
                    // Still stopped (e.g. in the background): drop the sound and fill again from the next packet.
                    flush()
                    return
                }
                schedule(buffer, on: node)
                node.play()
            }
        }
    }

    func stop() {
        queue.async { [self] in tearDown() }
    }

    private func record(_ packet: AudioPacket, arrivedAt now: UInt64) {
        serverSum += Double(Int64(packet.sendTime) - Int64(packet.captureTime)) / 1_000_000
        timedPackets += 1
        if let offset = clockOffset.withLock({ $0 }) {
            networkSum += Double(Int64(now) - (Int64(packet.sendTime) - offset)) / 1_000_000
            networkCount += 1
        }
        if let lastSendTime, packet.sendTime > lastSendTime { maxSendGap = max(maxSendGap, packet.sendTime - lastSendTime) }
        if let lastArrival { maxArrivalGap = max(maxArrivalGap, now - lastArrival) }
        lastSendTime = packet.sendTime
        lastArrival = now
    }

    /// Sound scheduled and not yet rendered, in seconds.
    private func queuedSeconds() -> Double {
        guard let node, let decoder else { return 0 }
        if let renderTime = node.lastRenderTime, let time = node.playerTime(forNodeTime: renderTime) {
            playbackPosition = time.sampleTime
        }
        return Double(max(0, scheduledEnd - playbackPosition)) / decoder.outputFormat.sampleRate
    }

    private func schedule(_ buffer: AVAudioPCMBuffer, on node: AVAudioPlayerNode) {
        let frames = Int(buffer.frameLength)
        let generation = generation
        queuedFrames += frames
        // Buffers play one after the other; after running dry, from where the node is now.
        _ = queuedSeconds()
        scheduledEnd = max(scheduledEnd, playbackPosition) + AVAudioFramePosition(frames)
        // `.dataRendered`, not `.dataPlayedBack`: the latter also waits for the output device's latency, so the queue
        // looked longer than it was (by 150 ms or more with Bluetooth) and packets were dropped until playback starved.
        node.scheduleBuffer(buffer, completionCallbackType: .dataRendered) { [weak self] _ in
            guard let self else { return }
            queue.async { self.played(frames, generation: generation) }
        }
    }

    private func played(_ frames: Int, generation: Int) {
        guard generation == self.generation else { return }
        queuedFrames -= frames
        guard queuedFrames <= 0 else { return }
        // Ran dry: pause so the next packets build up the margin again instead of playing one by one.
        queuedFrames = 0
        node?.pause()
        policy.underrun()
    }

    /// Drops what is scheduled and starts filling again (after the engine restarted).
    private func flush() {
        generation += 1
        node?.stop()
        queuedFrames = 0
        // Stopping rewinds the node's timeline.
        scheduledEnd = 0
        playbackPosition = 0
        policy.reset()
    }

    private func tearDown() {
        if let node {
            flush()
            AudioOutput.shared.detach(node)
        }
        node = nil
        decoder = nil
        lastSendTime = nil
        lastArrival = nil
        resetStatsWindow()
        latestStats.withLock { $0 = nil }
    }

    private func publishStatsIfDue() {
        let now = Date()
        let seconds = now.timeIntervalSince(statsStart)
        guard seconds >= Self.statsInterval, let decoder else { return }
        let stats = Stats(codec: decoder.format.codec, kilobitsPerSecond: Double(statsBytes * 8) / seconds / 1000,
                          bufferMilliseconds: queuedSeconds() * 1000,
                          outputMilliseconds: AudioOutput.shared.outputLatency * 1000,
                          serverMilliseconds: serverSum / Double(max(timedPackets, 1)),
                          networkMilliseconds: networkCount > 0 ? networkSum / Double(networkCount) : nil,
                          maxSendGapMilliseconds: Double(maxSendGap) / 1_000_000,
                          maxArrivalGapMilliseconds: Double(maxArrivalGap) / 1_000_000,
                          marginMilliseconds: (policy.margin ?? 0) * 1000, droppedPackets: policy.droppedPackets,
                          underruns: policy.underruns)
        latestStats.withLock { $0 = stats }
        statsStart = now
        resetStatsWindow()
    }

    private func resetStatsWindow() {
        statsBytes = 0
        serverSum = 0
        timedPackets = 0
        networkSum = 0
        networkCount = 0
        maxSendGap = 0
        maxArrivalGap = 0
    }
}
