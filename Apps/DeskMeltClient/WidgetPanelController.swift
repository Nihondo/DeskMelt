import AppKit
import DMClient
import DMClientUI
import DMLocalization
import SwiftUI

/// The chosen desktop widgets of a server over the screen of a remote window (G-103, the Mac side of G-102): a borderless
/// panel that dims the screen, shows `WidgetOverlayContent` and closes on Esc, a click or when another window becomes key.
/// While it is key the remote window is not, so `KeyboardForwarder` sends nothing to the remote machine.
@MainActor
final class WidgetPanelController: NSObject, NSWindowDelegate {
    static let shared = WidgetPanelController()

    private var panel: WidgetPanel?
    private var picker: NSWindow?

    var isShown: Bool { panel != nil }

    /// ⌃⌥⌘G or the DeskMelt menu: the widgets of `target`'s server come up, or go when they are up. With none chosen the
    /// user chooses first.
    func toggle(connection: HostConnection, over target: NSWindow?) {
        if isShown {
            close()
            return
        }
        // The picker is up: the widgets come after it, not over it (as Windows' `widget_panel::toggle`). Their one show
        // per connection is the picker's; a panel opened and closed meanwhile would end it (review 09b174a..aab214b).
        if let picker {
            // A Dock proxy may be the active app, as in `showPicker` (review aab214b..ccfcede, agy R4).
            NSApp.activate()
            picker.makeKeyAndOrderFront(nil)
            return
        }
        guard connection.supportsWidgets else { return }
        if connection.chosenWidgetKeys.isEmpty {
            showPicker(connection, over: target)
        } else {
            show(connection, over: target)
        }
    }

    func close() {
        guard let panel else { return }
        self.panel = nil
        panel.delegate = nil
        panel.orderOut(nil)
        panel.contentView = nil
    }

    private func show(_ connection: HostConnection, over target: NSWindow?) {
        close()
        guard let screen = target?.screen ?? NSScreen.main else { return }
        let panel = WidgetPanel(contentRect: screen.visibleFrame, styleMask: [.borderless], backing: .buffered, defer: false)
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.level = .floating
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary]
        panel.onCancel = { [weak self] in self?.close() }
        let hostKey = connection.hostKey
        panel.contentView = NSHostingView(rootView: WidgetOverlayContent(
            connection: connection,
            close: { [weak self] in self?.close() },
            choose: { [weak self, weak target] in
                self?.close()
                self?.showPicker(connection, over: target)
            }))
        panel.setAccessibilityIdentifier("WidgetPanel:" + hostKey)
        panel.delegate = self
        self.panel = panel
        // A Dock proxy may be the active app: the panel takes the keys from it too.
        NSApp.activate()
        panel.setFrame(screen.visibleFrame, display: false)
        panel.makeKeyAndOrderFront(nil)
    }

    private func showPicker(_ connection: HostConnection, over target: NSWindow?) {
        picker?.close()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 460, height: 560),
                              styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        window.title = L10n.text("Widgets")
        window.isReleasedWhenClosed = false
        // Done, the close button and ⌘W all end in `windowWillClose`, which lets the picker go.
        window.delegate = self
        window.contentViewController = NSHostingController(rootView: WidgetPickerView(connection: connection) { [weak self, weak window, weak target] in
            window?.close()
            guard let self else { return }
            // Chosen from ⌃⌥⌘G: the widgets come up once there are some.
            if connection.supportsWidgets, !connection.chosenWidgetKeys.isEmpty { self.show(connection, over: target) }
        })
        if let frame = target?.frame {
            window.setFrameOrigin(NSPoint(x: frame.midX - window.frame.width / 2, y: frame.midY - window.frame.height / 2))
        } else {
            window.center()
        }
        picker = window
        NSApp.activate()
        window.makeKeyAndOrderFront(nil)
    }

    // MARK: NSWindowDelegate

    /// The picker closed (Done, its close button or ⌘W): its view goes, which ends its pictures (`WidgetPickerView`'s
    /// `onDisappear`), and nothing keeps the window, the connection or the remote window. The view goes after the event
    /// that closed the window, which may be its own Done button.
    func windowWillClose(_ notification: Notification) {
        guard let window = notification.object as? NSWindow, window === picker else { return }
        picker = nil
        window.delegate = nil
        DispatchQueue.main.async { window.contentViewController = nil }
    }

    /// A click outside the panel (another window, another app) closes it.
    func windowDidResignKey(_ notification: Notification) {
        guard (notification.object as? NSWindow) === panel else { return }
        close()
    }
}

/// A borderless panel that can be key, so that Esc reaches it.
private final class WidgetPanel: NSPanel {
    var onCancel: (() -> Void)?

    override var canBecomeKey: Bool { true }

    override func cancelOperation(_ sender: Any?) {
        onCancel?()
    }
}
