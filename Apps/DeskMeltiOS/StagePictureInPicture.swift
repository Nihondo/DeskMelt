import AVKit
import DMClient
import DMClientUI
import OSLog
import Synchronization
import UIKit

/// The picture of the window on the stage in the system's Picture in Picture window (I-76): only the video, to watch. The
/// system starts it when the user asks (`start`), or when the user leaves the app and `startsOnLeave` is set.
///
/// The stream goes on while it is shown (`WindowStage.viewing`); paused there, or closed, nothing is sent.
@MainActor
final class StagePictureInPicture: NSObject {
    static var isSupported: Bool { PictureInPictureSupport.isSupported }

    private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "pip")

    private let stage: WindowStage
    private var controller: AVPictureInPictureController?
    /// The window whose video `controller` shows.
    private weak var surface: RemoteSurface?
    /// The user's pause button; the system asks for it from any thread.
    private let isPausedValue = Mutex(false)

    /// From the start the system announces until it has stopped.
    private(set) var isActive = false {
        didSet { if isActive != oldValue { onChange?() } }
    }
    /// What the streams and the sound go by. Once its window is gone it shows nothing, though the system says so only later.
    var state: StageActivity.PictureInPicture {
        guard isActive, surface != nil else { return .off }
        return isPausedValue.withLock { $0 } ? .paused : .playing
    }
    /// `isActive` or `state` changed.
    var onChange: (() -> Void)?
    /// The system starts it by itself when the user leaves the app with a window on the stage.
    var startsOnLeave = false {
        didSet {
            guard startsOnLeave != oldValue else { return }
            note("starts on leave: \(startsOnLeave)")
            updateSource()
        }
    }
    /// The user chose the menu item, and the system has not started it yet.
    private var isStartRequested = false

    init(stage: WindowStage) {
        self.stage = stage
        super.init()
    }

    /// The window on the stage changed, came or went (also whether its picture is shown at all).
    func stageDidChange() {
        let wanted = stage.isPresented && !stage.isControlsOnly ? stage.current : nil
        guard wanted !== surface || (wanted == nil) != (controller == nil) else { return }
        // The window that is shown over the other apps closed or left the stage: another window does not take its place there.
        // Without a source the system ends it also in the background, where it ignores `stopPictureInPicture`. `ended` goes on.
        if isActive, wanted == nil || surface?.isOpen != true {
            note("the window is gone")
            surface = nil
            controller?.contentSource = nil
            onChange?()
            return
        }
        surface = wanted
        updateSource(isNewSurface: true)
    }

    /// The controller has a source only while the picture may start, or is shown. `canStartPictureInPictureAutomaticallyFromInline`
    /// alone does not keep the system from starting it when the user leaves the app: it did so with the property false too
    /// (iPadOS 27, the stage fills the screen), so without a source there is nothing to start.
    private func updateSource(isNewSurface: Bool = false) {
        guard Self.isSupported, let surface else {
            if !isActive { controller = nil }
            return
        }
        guard startsOnLeave || isStartRequested || isActive else {
            controller?.contentSource = nil
            return
        }
        controller?.canStartPictureInPictureAutomaticallyFromInline = startsOnLeave
        guard isNewSurface || controller?.contentSource == nil else { return }
        let source = AVPictureInPictureController.ContentSource(sampleBufferDisplayLayer: surface.canvas.videoView.displayLayer, playbackDelegate: self)
        if let controller {
            controller.contentSource = source
        } else {
            let controller = AVPictureInPictureController(contentSource: source)
            controller.delegate = self
            // Live: nothing to skip.
            controller.requiresLinearPlayback = true
            controller.canStartPictureInPictureAutomaticallyFromInline = startsOnLeave
            self.controller = controller
        }
        note("source: possible=\(controller?.isPictureInPicturePossible ?? false)")
    }

    var canStart: Bool { Self.isSupported && surface != nil && !isActive }

    /// Only for a menu item the user chose: iOS apps must not start it by themselves. With a source that was just set the system
    /// says that it is possible and ignores the start without a word, so it is asked again until it starts (`will start`).
    func start() {
        guard canStart, !isStartRequested else { return }
        isStartRequested = true
        updateSource()
        Task { [weak self] in
            for attempt in 1...15 {
                guard let self, self.isStartRequested else { return }
                self.note("start \(attempt): possible=\(self.controller?.isPictureInPicturePossible ?? false)")
                if self.controller?.isPictureInPicturePossible == true { self.controller?.startPictureInPicture() }
                try? await Task.sleep(for: .milliseconds(200))
            }
            self?.endRequest()
        }
    }

    private func endRequest() {
        guard isStartRequested else { return }
        isStartRequested = false
        updateSource()
    }

    func stop() {
        guard isActive else { return }
        note("stop")
        controller?.stopPictureInPicture()
    }

    private func ended() {
        isPausedValue.withLock { $0 = false }
        isActive = false
        isStartRequested = false
        updateSource()
        stageDidChange()
    }

    /// AVKit documents no thread for its callbacks.
    private nonisolated func onMain(_ body: @escaping @MainActor @Sendable () -> Void) {
        if Thread.isMainThread { MainActor.assumeIsolated(body) } else { DispatchQueue.main.async(execute: body) }
    }

    private func note(_ text: String) {
        Self.logger.notice("\(text, privacy: .public)")
        #if DEBUG
        PictureInPictureProbe.note(text)
        #endif
    }
}

extension StagePictureInPicture: AVPictureInPictureControllerDelegate {
    nonisolated func pictureInPictureControllerWillStartPictureInPicture(_ controller: AVPictureInPictureController) {
        onMain { self.note("will start"); self.isActive = true; self.endRequest() }
    }

    nonisolated func pictureInPictureControllerDidStartPictureInPicture(_ controller: AVPictureInPictureController) {
        onMain { self.note("did start") }
    }

    nonisolated func pictureInPictureController(_ controller: AVPictureInPictureController, failedToStartPictureInPictureWithError error: any Error) {
        let reason = String(describing: error)
        onMain { self.note("failed to start: \(reason)"); self.ended() }
    }

    nonisolated func pictureInPictureControllerWillStopPictureInPicture(_ controller: AVPictureInPictureController) {
        onMain { self.note("will stop") }
    }

    nonisolated func pictureInPictureControllerDidStopPictureInPicture(_ controller: AVPictureInPictureController) {
        onMain { self.note("did stop"); self.ended() }
    }

    /// Back to the app: the stage still shows the window.
    nonisolated func pictureInPictureController(_ controller: AVPictureInPictureController,
                                                restoreUserInterfaceForPictureInPictureStopWithCompletionHandler completionHandler: @escaping (Bool) -> Void) {
        nonisolated(unsafe) let completionHandler = completionHandler
        onMain { self.note("restore"); completionHandler(self.stage.isPresented) }
    }
}

extension StagePictureInPicture: AVPictureInPictureSampleBufferPlaybackDelegate {
    nonisolated func pictureInPictureController(_ controller: AVPictureInPictureController, setPlaying playing: Bool) {
        isPausedValue.withLock { $0 = !playing }
        onMain { self.note("playing=\(playing)"); self.onChange?(); self.controller?.invalidatePlaybackState() }
    }

    /// Live: a range without an end (the header's rule), from before any time the layer can have.
    nonisolated func pictureInPictureControllerTimeRangeForPlayback(_ controller: AVPictureInPictureController) -> CMTimeRange {
        CMTimeRange(start: .negativeInfinity, duration: .positiveInfinity)
    }

    nonisolated func pictureInPictureControllerIsPlaybackPaused(_ controller: AVPictureInPictureController) -> Bool {
        isPausedValue.withLock { $0 }
    }

    nonisolated func pictureInPictureController(_ controller: AVPictureInPictureController, didTransitionToRenderSize newRenderSize: CMVideoDimensions) {
        let size = "\(newRenderSize.width)x\(newRenderSize.height)"
        onMain { self.note("render size \(size)") }
    }

    nonisolated func pictureInPictureController(_ controller: AVPictureInPictureController, skipByInterval skipInterval: CMTime,
                                                completion completionHandler: @escaping () -> Void) {
        completionHandler()
    }
}
