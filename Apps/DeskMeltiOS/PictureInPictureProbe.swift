#if DEBUG
import AVFoundation
import UIKit

/// For the tests of Picture in Picture on a device (`PictureInPictureUITests`, I-76): with `-DMPictureInPictureProbe`, what
/// happens goes to `Library/pip-probe.log` with the state of the picture every two seconds.
enum PictureInPictureProbe {
    static let isRequested = ProcessInfo.processInfo.arguments.contains("-DMPictureInPictureProbe")
    private static let file = URL.libraryDirectory.appending(path: "pip-probe.log")
    private static let queue = DispatchQueue(label: "DeskMelt.pipProbe")

    static func note(_ text: String) {
        guard isRequested else { return }
        let line = "\(Date.now.formatted(.iso8601.time(includingFractionalSeconds: true))) \(text)\n"
        queue.async {
            if let handle = try? FileHandle(forWritingTo: file) {
                defer { try? handle.close() }
                _ = try? handle.seekToEnd()
                try? handle.write(contentsOf: Data(line.utf8))
            } else {
                try? Data(line.utf8).write(to: file)
            }
        }
    }

    @MainActor static func start(stage: WindowStage, pictureInPicture: StagePictureInPicture) {
        guard isRequested else { return }
        queue.async { try? FileManager.default.removeItem(at: file) }
        let session = AVAudioSession.sharedInstance()
        note("started: supported=\(StagePictureInPicture.isSupported) category=\(session.category.rawValue) options=\(session.categoryOptions.rawValue)")
        Task { @MainActor in
            while true {
                try? await Task.sleep(for: .seconds(2))
                let app = ["active", "inactive", "background"][UIApplication.shared.applicationState.rawValue]
                guard let surface = stage.current else { note("state app=\(app) no window"); continue }
                let renderer = surface.videoRenderer
                note("state app=\(app) pip=\(pictureInPicture.isActive) can=\(pictureInPicture.canStart) activity=\(surface.activity.rawValue) "
                    + "renderer=\(renderer.status.rawValue) flush=\(renderer.requiresFlushToResumeDecoding) stream=\(surface.streamID) "
                    + "status=\(surface.status.map { String(describing: $0) } ?? "-") size=\(surface.remoteWindow.frame.size) "
                    + "stats=\(surface.overlay.client?.text ?? "-") audio=\(surface.overlay.audio?.text ?? "-")")
            }
        }
    }
}
#endif
