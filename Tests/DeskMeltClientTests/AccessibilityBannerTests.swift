import SwiftUI
import Testing

@MainActor
struct AccessibilityBannerTests {
    /// The main window's split view asks for the size at almost no width. Text that insists on its full height there made the
    /// content taller than the window: the banner and the server list were outside it (G-115).
    @Test(arguments: [AccessibilityAccess.Scope.none, .someApps])
    func doesNotForceTheWindowTaller(scope: AccessibilityAccess.Scope) {
        let host = NSHostingController(rootView: AccessibilityBanner(scope: scope))
        #expect(host.sizeThatFits(in: CGSize(width: 1, height: 1)).height < 200)
    }
}
