import SwiftUI

#if os(macOS)
import AppKit

/// A page of a Settings window shown in `SidebarSettings`.
public protocol SidebarSettingsPage: Hashable, Identifiable, Sendable {
    /// Already localized.
    var title: String { get }
    var systemImage: String { get }
}

/// A Settings window with a sidebar of pages on the left (like System Settings) instead of tabs.
public struct SidebarSettings<Page: SidebarSettingsPage, Detail: View>: View {
    private let pages: [Page]
    private let detail: (Page) -> Detail
    @State private var selection: Page

    public init(pages: [Page], @ViewBuilder detail: @escaping (Page) -> Detail) {
        precondition(!pages.isEmpty)
        self.pages = pages
        self.detail = detail
        _selection = State(initialValue: pages[0])
    }

    public var body: some View {
        NavigationSplitView {
            List(pages, selection: Binding<Page?>(get: { selection }, set: { selection = $0 ?? selection })) { page in
                Label(page.title, systemImage: page.systemImage)
                    .tag(page)
            }
            .navigationSplitViewColumnWidth(min: 160, ideal: 180, max: 220)
            .toolbar(removing: .sidebarToggle)
        } detail: {
            detail(selection)
                .navigationTitle(selection.title)
        }
        // Fixed width; the height opens at 440 and can be resized down to 320 or up (the pages are Forms that scroll when it is short).
        .frame(minWidth: Self.width, idealWidth: Self.width, maxWidth: Self.width, minHeight: Self.minimumHeight, idealHeight: Self.idealHeight)
        .background(VerticalResizing())
    }

    static var width: CGFloat { 700 }
    static var minimumHeight: CGFloat { 320 }
    static var idealHeight: CGFloat { 440 }
}

/// A SwiftUI `Settings` window has no resizable style, so the frame above alone leaves it fixed (no resize cursor on its
/// edges), and SwiftUI takes the style away again after it is set once (measured 2026-11-16 in a real `Settings`
/// scene). This keeps `.resizable` on the hosting window by observing its style mask; the size limits (fixed width,
/// the height free) come from the frame.
private struct VerticalResizing: NSViewRepresentable {
    func makeNSView(context: Context) -> WindowConfigurator {
        WindowConfigurator()
    }

    func updateNSView(_ view: WindowConfigurator, context: Context) {
        view.keepResizable()
    }

    final class WindowConfigurator: NSView {
        private var observation: NSKeyValueObservation?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            observation = nil
            keepResizable()
            observation = window?.observe(\.styleMask, options: [.new]) { window, _ in
                if !window.styleMask.contains(.resizable) { window.styleMask.insert(.resizable) }
            }
        }

        func keepResizable() {
            guard let window, !window.styleMask.contains(.resizable) else { return }
            window.styleMask.insert(.resizable)
        }
    }
}
#endif
