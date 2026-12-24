import Foundation
import IOKit.pwr_mgt

/// Keeps the display awake and the screen unlocked while clients are connected, or always with "Keep Screen
/// Unlocked": with the display asleep the window server stops drawing, so there would be nothing to capture, and once
/// the screen locks, injected input reaches the lock screen instead of apps. Declaring user activity resets the idle
/// time, so neither the screen saver nor the lock after it starts.
@MainActor
final class SleepPreventer {
    private static let activityInterval: TimeInterval = 30

    private var assertionID: IOPMAssertionID?
    private var activityTimer: Timer?

    func update(hasClients: Bool, keepsUnlocked: Bool) {
        let isActive = hasClients || keepsUnlocked
        if isActive, assertionID == nil {
            var id = IOPMAssertionID(0)
            let status = IOPMAssertionCreateWithName(kIOPMAssertPreventUserIdleDisplaySleep as CFString,
                                                     IOPMAssertionLevel(kIOPMAssertionLevelOn),
                                                     "DeskMelt clients are connected" as CFString, &id)
            if status == kIOReturnSuccess { assertionID = id }
            Self.declareUserActivity()
            activityTimer = Timer.scheduledTimer(withTimeInterval: Self.activityInterval, repeats: true) { _ in
                Self.declareUserActivity()
            }
        } else if !isActive, let id = assertionID {
            IOPMAssertionRelease(id)
            assertionID = nil
            activityTimer?.invalidate()
            activityTimer = nil
        }
    }

    /// Same effect as `caffeinate -u`; also wakes a sleeping display. Safe from any thread.
    nonisolated static func declareUserActivity() {
        var id = IOPMAssertionID(0)
        if IOPMAssertionDeclareUserActivity("DeskMelt" as CFString, kIOPMUserActiveLocal, &id) == kIOReturnSuccess {
            IOPMAssertionRelease(id)
        }
    }
}
