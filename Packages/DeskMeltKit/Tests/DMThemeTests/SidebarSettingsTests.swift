#if os(macOS)
import AppKit
import SwiftUI
import Testing
@testable import DMTheme

private enum TestPage: String, CaseIterable, SidebarSettingsPage {
    case first, second
    var id: String { rawValue }
    var title: String { rawValue }
    var systemImage: String { "gear" }
}

@MainActor
struct SidebarSettingsTests {
    /// A SwiftUI `Settings` window has no resizable style and SwiftUI takes it away again after it is set (measured in
    /// a real `Settings` scene, 2026-11-16: no resize cursor on the edges of the server's and the client's Settings).
    /// `SidebarSettings` must add `.resizable` and keep it.
    @Test func settingsWindowStaysResizable() {
        _ = NSApplication.shared
        let hosting = NSHostingController(rootView: SidebarSettings(pages: Array(TestPage.allCases)) { page in
            Text(page.title)
        })
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 440),
                              styleMask: [.titled, .closable], backing: .buffered, defer: true)
        #expect(!window.styleMask.contains(.resizable))
        window.contentViewController = hosting
        hosting.view.layoutSubtreeIfNeeded()
        #expect(window.styleMask.contains(.resizable))
        window.styleMask.remove(.resizable) // what SwiftUI does to a Settings window
        #expect(window.styleMask.contains(.resizable))
    }
}
#endif
