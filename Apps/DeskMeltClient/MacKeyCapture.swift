import AppKit
import DMClientUI
import DMInput
import SwiftUI

/// The key mapping screen's way of asking for a key on the Mac (G-64): a view that, while it is active, takes the key presses
/// of this app's windows with a local event monitor, tells the screen which key it was and keeps it from everything else.
/// A modifier key going down and Caps Lock are told as the keys they are (with no modifiers), so that the screen can say they
/// cannot be mapped.
@MainActor
let macKeyCaptureProvider: KeyCaptureProvider = { isActive, onKey in
    AnyView(MacKeyCaptureView(isActive: isActive, onKey: onKey))
}

private struct MacKeyCaptureView: NSViewRepresentable {
    let isActive: Bool
    let onKey: (CapturedKey) -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSView { NSView() }

    func updateNSView(_ view: NSView, context: Context) {
        context.coordinator.update(isActive: isActive, onKey: onKey)
    }

    static func dismantleNSView(_ view: NSView, coordinator: Coordinator) {
        coordinator.update(isActive: false, onKey: { _ in })
    }

    @MainActor
    final class Coordinator {
        private var monitor: Any?
        private var onKey: (CapturedKey) -> Void = { _ in }

        func update(isActive: Bool, onKey: @escaping (CapturedKey) -> Void) {
            self.onKey = onKey
            if isActive, monitor == nil {
                monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .flagsChanged]) { [weak self] event in
                    guard let self else { return event }
                    if event.type == .flagsChanged {
                        // The key went down (a modifier going up, or Caps Lock being turned off, is not a press).
                        let modifiers = UInt64(event.modifierFlags.rawValue)
                        if event.keyCode == 0x39 || ModifierKey.isDown(keyCode: event.keyCode, modifiers: modifiers) {
                            onKey(CapturedKey(keyCode: event.keyCode, modifiers: 0))
                        }
                    } else if !event.isARepeat {
                        // The device-independent modifier bits of an NSEvent are those of CGEventFlags.
                        let modifiers = UInt64(event.modifierFlags.rawValue) & 0x003F_0000
                        onKey(CapturedKey(keyCode: event.keyCode, modifiers: modifiers))
                    }
                    return nil
                }
            } else if !isActive, let monitor {
                NSEvent.removeMonitor(monitor)
                self.monitor = nil
            }
        }
    }
}
