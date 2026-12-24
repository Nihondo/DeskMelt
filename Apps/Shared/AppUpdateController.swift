import Combine
import Foundation
import Observation
import Sparkle

/// The Sparkle updater of a Mac app (DeskMelt and DeskMelt Server each have their own feed; see `SUFeedURL` in project.yml).
/// The app touches `shared` once at launch, which starts the scheduled checks.
///
/// Updates are never installed without asking (`SUAllowsAutomaticUpdates` is off): a server that updated itself could
/// refuse the clients that are still on the old version, and it may be the only way to reach that Mac.
@MainActor @Observable
final class AppUpdateController: NSObject {
    static let shared = AppUpdateController()

    private(set) var canCheckForUpdates = false
    private(set) var lastUpdateCheckDate: Date?
    /// Stored by Sparkle in the app's defaults.
    var checksAutomatically = false {
        didSet {
            guard checksAutomatically != oldValue else { return }
            controller.updater.automaticallyChecksForUpdates = checksAutomatically
        }
    }

    @ObservationIgnored private var controller: SPUStandardUpdaterController!
    @ObservationIgnored private var observations: Set<AnyCancellable> = []

    private override init() {
        super.init()
        controller = SPUStandardUpdaterController(startingUpdater: true, updaterDelegate: nil, userDriverDelegate: self)
        let updater = controller.updater
        checksAutomatically = updater.automaticallyChecksForUpdates
        updater.publisher(for: \.canCheckForUpdates)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] value in MainActor.assumeIsolated { self?.canCheckForUpdates = value } }
            .store(in: &observations)
        updater.publisher(for: \.lastUpdateCheckDate)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] value in MainActor.assumeIsolated { self?.lastUpdateCheckDate = value } }
            .store(in: &observations)
    }

    /// A check the user asked for: Sparkle shows its progress and the result.
    func checkForUpdates() {
        controller.checkForUpdates(nil)
    }
}

extension AppUpdateController: SPUStandardUserDriverDelegate {
    /// The server has no Dock icon, and the client hides its own while remote apps have theirs. Sparkle's alert, which a
    /// scheduled check shows without taking the focus, is the reminder; this tells Sparkle that it is intended.
    nonisolated var supportsGentleScheduledUpdateReminders: Bool { true }
}
