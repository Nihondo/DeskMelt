import AppKit
import CoreGraphics
import DMProtocol

/// Finds a system dialog of another process that no window of the list shows (M-21): `WindowCatalog` offers layer 0
/// only, so SecurityAgent (layer 1000, keychain prompts) and CoreServicesUIAgent (layer 8, the first opening of a
/// downloaded app) are seen only on the entire screen. Measured on macOS 27.2: `docs/tests/m21-system-dialogs-20261203/`.
enum SystemDialogDetector {
    /// The processes whose dialogs are announced. The authentication of System Settings is its own window (layer 0),
    /// which the list offers.
    static let bundleIDs: Set<String> = ["com.apple.SecurityAgent", "com.apple.coreservices.uiagent"]
    private static let minimumSize = CGSize(width: 100, height: 60)

    struct Process: Equatable {
        var bundleID: String
        var name: String
    }

    /// The first dialog in `windows` (`CGWindowListCopyWindowInfo` entries, front to back). `displays` are the screens'
    /// bounds in the order of `WindowCatalog.displays(in:)`, whose window IDs `displayWindowID(index:)` gives.
    static func find(windows: [[String: Any]], process: (pid_t) -> Process?, displays: [CGRect]) -> RemoteSystemDialog? {
        for window in windows {
            guard (window[kCGWindowLayer as String] as? Int ?? 0) > 0,
                  (window[kCGWindowAlpha as String] as? Double ?? 1) > 0,
                  let boundsInfo = window[kCGWindowBounds as String] as? NSDictionary,
                  let bounds = CGRect(dictionaryRepresentation: boundsInfo),
                  bounds.width >= minimumSize.width, bounds.height >= minimumSize.height,
                  let pid = window[kCGWindowOwnerPID as String] as? Int,
                  let owner = process(pid_t(pid)), bundleIDs.contains(owner.bundleID) else { continue }
            let center = CGPoint(x: bounds.midX, y: bounds.midY)
            let index = displays.firstIndex { $0.contains(center) } ?? 0
            return RemoteSystemDialog(bundleID: owner.bundleID, appName: owner.name,
                                      displayWindowID: WindowInfo.displayWindowID(index: index))
        }
        return nil
    }

    /// Read every second with the session state (`SessionMonitor.current()`).
    static func current() -> RemoteSystemDialog? {
        let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
            as? [[String: Any]] ?? []
        // One process owns several windows: ask about each process once.
        var processes: [pid_t: Process?] = [:]
        return find(windows: windows, process: { pid in
            if let known = processes[pid] { return known }
            let app = NSRunningApplication(processIdentifier: pid)
            let process = app?.bundleIdentifier.map { Process(bundleID: $0, name: app?.localizedName ?? $0) }
            processes[pid] = process
            return process
        }, displays: displayBounds())
    }

    /// The active displays in the order of `WindowCatalog.displays(in:)`: the main display first, then by position.
    /// `CGDisplayBounds` and the window bounds share the global coordinates (origin at the top left of the main display).
    static func displayBounds() -> [CGRect] {
        var count: UInt32 = 0
        guard CGGetActiveDisplayList(0, nil, &count) == .success, count > 0 else { return [] }
        var ids = [CGDirectDisplayID](repeating: 0, count: Int(count))
        guard CGGetActiveDisplayList(count, &ids, &count) == .success else { return [] }
        let mainID = CGMainDisplayID()
        return ids.prefix(Int(count)).map { ($0, CGDisplayBounds($0)) }
            .sorted { ($0.0 == mainID ? 0 : 1, $0.1.minX, $0.1.minY) < ($1.0 == mainID ? 0 : 1, $1.1.minX, $1.1.minY) }
            .map(\.1)
    }
}
