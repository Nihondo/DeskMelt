@preconcurrency import AVFAudio
#if os(macOS)
import AudioToolbox
#endif
import DMAudio
import DMAudioObjC
import DMProtocol
import DMTransport
import Foundation
import os
import Synchronization

/// The client's one audio engine; the player of every connected server is mixed into its main mixer.
/// The engine runs only while some server plays, so DeskMelt does not hold the output device otherwise, and never while
/// the app is in the background (iOS, without Picture in Picture) or another app's sound interrupts it: iOS stops the IO then, and playing a node
/// without it raises an exception ("player did not see an IO cycle") that crashed the iPad app (I-69).
///
/// Lock order: a player's queue may wait for this one (`queue.sync`); this one reaches the players only with `async`.
final class AudioOutput: @unchecked Sendable {
    static let shared = AudioOutput()
    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltClient", category: "audio")
    /// A short IO cycle, so that rendered sound reaches the device sooner (the usual one is 512 frames, about 11 ms).
    /// The system may choose another; the overlay's output figure shows what it is.
    private static let ioBufferDuration: TimeInterval = 0.005

    private struct Suspension {
        var isInBackground = false
        var isInterrupted = false
    }

    private struct Player {
        /// The engine stopped or restarted: what was scheduled is gone, fill again.
        var onRestart: @Sendable () -> Void
        /// The engine was replaced: attach a new node. The old engine comes along so that it outlives the old node's use.
        var onReset: @Sendable (AVAudioEngine) -> Void
    }

    private let queue = DispatchQueue(label: "DeskMelt.audioOutput")
    private let makeEngine: () -> AVAudioEngine
    private var engine: AVAudioEngine
    private var configurationObserver: (any NSObjectProtocol)?
    private var sessionObservers: [any NSObjectProtocol] = []
    /// This app made the audio session active (iOS); it is let go of in the background.
    private var isSessionActive = false
    private var players: [ObjectIdentifier: Player] = [:]
    /// Changed at once, before the work on `queue`, so that no packet is played in between.
    private let suspension = Mutex(Suspension())

    /// The tests pass an engine that renders without an output device.
    init(makeEngine: @escaping () -> AVAudioEngine = { AVAudioEngine() }) {
        self.makeEngine = makeEngine
        engine = makeEngine()
        configureSession()
        observeConfiguration()
        #if os(iOS)
        // A call or Siri interrupts the session and stops the engine; it does not start again by itself.
        sessionObservers.append(NotificationCenter.default.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: nil) {
            [weak self] notification in
            let type = (notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt).flatMap(AVAudioSession.InterruptionType.init)
            switch type {
            case .began: self?.setInterrupted(true)
            case .ended: self?.setInterrupted(false)
            default: break
            }
        })
        sessionObservers.append(NotificationCenter.default.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: nil) {
            [weak self] _ in self?.replaceEngine()
        })
        #endif
    }

    deinit {
        (sessionObservers + [configurationObserver].compactMap(\.self)).forEach(NotificationCenter.default.removeObserver)
    }

    /// Nothing may be played now: the app is in the background or its sound is interrupted. Safe from any thread.
    var isSuspended: Bool { suspension.withLock { $0.isInBackground || $0.isInterrupted } }

    /// The end of an interruption is not always told while the app is in the background, so coming back ends it too.
    func setInBackground(_ isInBackground: Bool) {
        suspension.withLock {
            $0.isInBackground = isInBackground
            if !isInBackground { $0.isInterrupted = false }
        }
        applySuspension()
    }

    func setInterrupted(_ isInterrupted: Bool) {
        suspension.withLock { $0.isInterrupted = isInterrupted }
        applySuspension()
    }

    private func applySuspension() {
        queue.async { [self] in
            guard isSuspended else { return restartEngine() }
            engine.stop()
            #if os(iOS)
            // Also when the last player is gone: the session stays active after it, so that a server's next sound starts
            // at once. An interrupted session is inactive already.
            if isSessionActive, suspension.withLock({ $0.isInBackground }) {
                try? AVAudioSession.sharedInstance().setActive(false, options: [.notifyOthersOnDeactivation])
                isSessionActive = false
            }
            #endif
            players.values.forEach { $0.onRestart() }
        }
    }

    /// Plays `node`, starting the engine if the system stopped it. False when that is not possible now; the caller drops
    /// its sound and tries again with later packets.
    func play(_ node: AVAudioPlayerNode) -> Bool {
        queue.sync {
            guard !isSuspended, node.engine === engine, engine.isRunning || startEngine() else { return false }
            var reason: NSString?
            if DMAudioPlayerNodeTryPlay(node, &reason) { return true }
            // The system stopped the IO before it told the app (a lock or an app switch in progress).
            Self.logger.notice("cannot play now: \(reason ?? "unknown", privacy: .public)")
            engine.stop()
            players.values.forEach { $0.onRestart() }
            return false
        }
    }

    /// Whether the engine runs now. An engine started without an active session claims to run but has no IO.
    private func startEngine() -> Bool {
        guard !isSuspended else { return false }
        do {
            #if os(iOS)
            try AVAudioSession.sharedInstance().setActive(true)
            isSessionActive = true
            #endif
            setIOBufferSize()
            try engine.start()
        } catch {
            Self.logger.notice("cannot start the audio engine: \(String(describing: error), privacy: .public)")
            return false
        }
        return engine.isRunning
    }

    private func configureSession() {
        #if os(iOS)
        // iOS mixes app audio through the session; play even with the silent switch on, like a media app.
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .default, options: [.mixWithOthers])
        try? AVAudioSession.sharedInstance().setPreferredIOBufferDuration(Self.ioBufferDuration)
        #endif
    }

    private func observeConfiguration() {
        if let configurationObserver { NotificationCenter.default.removeObserver(configurationObserver) }
        configurationObserver = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil) {
            [weak self] _ in
            guard let self else { return }
            queue.async { self.restartEngine() }
        }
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

    /// The node is attached even when the engine cannot start now (in the background); `play` starts it later.
    func attach(_ node: AVAudioPlayerNode, format: AVAudioFormat, onRestart: @escaping @Sendable () -> Void,
                onReset: @escaping @Sendable (AVAudioEngine) -> Void) {
        queue.sync {
            engine.attach(node)
            engine.connect(node, to: engine.mainMixerNode, format: format)
            players[ObjectIdentifier(node)] = Player(onRestart: onRestart, onReset: onReset)
            if !engine.isRunning { _ = startEngine() }
        }
    }

    /// Time from the engine rendering a sample until it is heard (large for Bluetooth headphones).
    var outputLatency: TimeInterval {
        queue.sync { engine.outputNode.presentationLatency }
    }

    /// For the tests.
    var isEngineRunning: Bool { queue.sync { engine.isRunning } }
    func isAttached(_ node: AVAudioPlayerNode) -> Bool { queue.sync { node.engine === engine } }

    func detach(_ node: AVAudioPlayerNode) {
        queue.sync {
            // A node of an engine that was replaced meanwhile is not this engine's to detach.
            if node.engine === engine { engine.detach(node) }
            players.removeValue(forKey: ObjectIdentifier(node))
            if players.isEmpty { engine.stop() }
        }
    }

    /// The output device changed, or the sound may go on.
    private func restartEngine() {
        guard !players.isEmpty else { return }
        if !isSuspended { _ = startEngine() }
        players.values.forEach { $0.onRestart() }
    }

    /// The system's audio server restarted: the engine, its nodes and the session's settings are void.
    func replaceEngine() {
        queue.async { [self] in
            let old = engine
            let resets = players.values.map(\.onReset)
            players.removeAll()
            engine = makeEngine()
            isSessionActive = false
            configureSession()
            observeConfiguration()
            resets.forEach { $0(old) }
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
    private let output: AudioOutput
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

    init(output: AudioOutput = .shared) {
        self.output = output
    }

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
                self.decoder = decoder
                node = attachNode(format: decoder.outputFormat)
                statsStart = Date()
            } catch {
                Self.logger.error("cannot play remote sound: \(String(describing: error), privacy: .public)")
            }
        }
    }

    private func attachNode(format: AVAudioFormat) -> AVAudioPlayerNode {
        let node = AVAudioPlayerNode()
        output.attach(node, format: format, onRestart: { [weak self] in
            guard let self else { return }
            queue.async { self.flush() }
        }, onReset: { [weak self] oldEngine in
            guard let self else { return }
            queue.async { withExtendedLifetime(oldEngine) { self.replaceNode() } }
        })
        return node
    }

    /// The engine was replaced: the node is of no use any more, the decoder goes on.
    private func replaceNode() {
        guard let decoder, let old = node else { return }
        flush()
        output.detach(old)
        node = attachNode(format: decoder.outputFormat)
    }

    func handle(_ packet: AudioPacket) {
        queue.async { [self] in
            guard let decoder, let node else { return }
            // In the background or interrupted: nothing is decoded, and what was scheduled is not kept for later.
            if output.isSuspended {
                if queuedFrames > 0 { flush() }
                return
            }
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
                schedule(buffer, on: node)
                // Not possible now: drop the sound and fill again from the next packet.
                if !output.play(node) { flush() }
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
        // Before the engine's first IO cycle the render time holds neither time, and asking with it raises an exception (I-69).
        if let renderTime = node.lastRenderTime, renderTime.isSampleTimeValid || renderTime.isHostTimeValid,
           let time = node.playerTime(forNodeTime: renderTime), time.isSampleTimeValid {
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

    /// Sound scheduled and not yet rendered, for the tests; waits for the packets handed over before.
    var scheduledFrames: Int { queue.sync { queuedFrames } }
    var currentNode: AVAudioPlayerNode? { queue.sync { node } }

    /// Drops what is scheduled and starts filling again (after the engine stopped or restarted). The figures start again
    /// too: the time without sound is not a pause between two packets.
    private func flush() {
        generation += 1
        node?.stop()
        queuedFrames = 0
        // Stopping rewinds the node's timeline.
        scheduledEnd = 0
        playbackPosition = 0
        policy.reset()
        resetStats()
    }

    private func tearDown() {
        if let node {
            flush()
            output.detach(node)
        }
        node = nil
        decoder = nil
        resetStats()
    }

    private func resetStats() {
        lastSendTime = nil
        lastArrival = nil
        statsStart = Date()
        resetStatsWindow()
        latestStats.withLock { $0 = nil }
    }

    private func publishStatsIfDue() {
        let now = Date()
        let seconds = now.timeIntervalSince(statsStart)
        guard seconds >= Self.statsInterval, let decoder else { return }
        let stats = Stats(codec: decoder.format.codec, kilobitsPerSecond: Double(statsBytes * 8) / seconds / 1000,
                          bufferMilliseconds: queuedSeconds() * 1000,
                          outputMilliseconds: output.outputLatency * 1000,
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
