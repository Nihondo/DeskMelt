@preconcurrency import AVFAudio
import CoreMedia
import DMAudio
import Foundation
import os
@preconcurrency import ScreenCaptureKit

/// Captures the sound of some apps, or of the whole Mac except DeskMelt, through a ScreenCaptureKit stream whose
/// video is a discarded 2x2 frame per second. ScreenCaptureKit filters audio by app, not by window.
/// State is confined to the queue passed to `init`, which also receives the samples.
final class AudioCaptureSession: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    enum Target: Equatable {
        case apps(Set<pid_t>)
        case entireMac
    }

    typealias SampleHandler = (AVAudioPCMBuffer, _ captureTime: UInt64) -> Void
    typealias StopHandler = (Error) -> Void

    private let queue: DispatchQueue
    private let sampleHandler: SampleHandler
    private let stopHandler: StopHandler
    private var stream: SCStream?
    private var target: Target?
    /// The target the stream's filter was built from, with the processes actually included.
    private var applied: Target?
    /// Ignores shareable-content lookups that finished after a newer target was set.
    private var generation = 0
    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "audio")

    init(queue: DispatchQueue, sampleHandler: @escaping SampleHandler, stopHandler: @escaping StopHandler) {
        self.queue = queue
        self.sampleHandler = sampleHandler
        self.stopHandler = stopHandler
        super.init()
    }

    /// Call on the capture queue. With no apps, capture stops until there are some again.
    func setTarget(_ target: Target) {
        guard target != self.target else { return }
        self.target = target
        refresh()
    }

    /// Call on the capture queue. A shareable-content lookup still on its way is ignored: it would start the stream again
    /// after the last window closed, or next to the process tap of the whole Mac (review of f1bbcef..f1c51b2, 2026-12-04).
    func stop() {
        generation += 1
        target = nil
        stopStream()
    }

    private func refresh() {
        guard let target else { return }
        generation += 1
        let generation = generation
        Task { [weak self] in
            let content = await Self.content(for: target)
            guard let self else { return }
            queue.async {
                guard generation == self.generation else { return }
                guard let content else {
                    return Self.logger.error("audio: no shareable content for \(String(describing: target), privacy: .public)")
                }
                self.apply(target, content: content)
            }
        }
    }

    /// The shareable content to build the filter from. The full list (`onScreenWindowsOnly: false`) took about 8 s on
    /// a Mac with many windows and held up the video capture of the window just opened (replayd serves one request at a
    /// time, G-79), so the apps of the windows shown are looked up in the on-screen list first; the full list is fetched
    /// only when an app is missing there (a minimized window). The whole Mac needs the full list: DeskMelt's own apps
    /// are left out even when they show no window.
    private static func content(for target: Target) async -> SCShareableContent? {
        if case .apps(let processIDs) = target,
           let onScreen = try? await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true),
           !needsFullContent(processIDs, found: onScreen.applications.map(\.processID)) {
            return onScreen
        }
        do {
            return try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: false)
        } catch {
            logger.error("audio: shareable content lookup failed: \(String(describing: error), privacy: .public)")
            return nil
        }
    }

    /// True when some of `processIDs` are not among the apps `found` in the on-screen list.
    static func needsFullContent(_ processIDs: Set<pid_t>, found: [pid_t]) -> Bool {
        !processIDs.isSubset(of: found)
    }

    private func apply(_ target: Target, content: SCShareableContent) {
        guard let display = content.displays.first else { return }
        let filter: SCContentFilter
        let resolved: Target
        switch target {
        case .apps(let processIDs):
            let apps = WindowCatalog.audioApps(forProcessIDs: processIDs, in: content)
            guard !apps.isEmpty else {
                stopStream()
                return
            }
            resolved = .apps(Set(apps.map(\.processID)))
            filter = SCContentFilter(display: display, including: apps, exceptingWindows: [])
        case .entireMac:
            resolved = .entireMac
            filter = SCContentFilter(display: display, excludingApplications: WindowCatalog.ownApps(in: content),
                                     exceptingWindows: [])
        }
        guard resolved != applied || stream == nil else { return }
        Self.logger.info("audio target: \(String(describing: resolved), privacy: .public) (\(self.stream == nil ? "new stream" : "filter update", privacy: .public))")
        applied = resolved
        if let stream {
            stream.updateContentFilter(filter, completionHandler: nil)
            return
        }
        let stream = SCStream(filter: filter, configuration: Self.configuration(), delegate: self)
        do {
            try stream.addStreamOutput(self, type: .audio, sampleHandlerQueue: queue)
            // Without a screen output ScreenCaptureKit logs every frame it has to drop.
            try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
        } catch {
            stopHandler(error)
            return
        }
        self.stream = stream
        stream.startCapture { [weak self] error in
            guard let self, let error else { return }
            queue.async { self.stopHandler(error) }
        }
    }

    private func stopStream() {
        stream?.stopCapture(completionHandler: nil)
        stream = nil
        applied = nil
    }

    private static func configuration() -> SCStreamConfiguration {
        let configuration = SCStreamConfiguration()
        configuration.capturesAudio = true
        configuration.sampleRate = 48_000
        configuration.channelCount = 2
        configuration.excludesCurrentProcessAudio = true
        configuration.width = 2
        configuration.height = 2
        configuration.minimumFrameInterval = CMTime(value: 1, timescale: 1)
        configuration.showsCursor = false
        return configuration
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .audio, stream === self.stream, let buffer = AVAudioPCMBuffer(copying: sampleBuffer) else { return }
        // Presentation times are on the host clock, the same time base as HostClock.
        let presentationTime = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
        let captureTime = UInt64(max(0, CMTimeConvertScale(presentationTime, timescale: 1_000_000_000, method: .default).value))
        sampleHandler(buffer, captureTime)
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        queue.async { [self] in
            guard stream === self.stream else { return }
            stopStream()
            stopHandler(error)
        }
    }
}
