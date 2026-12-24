import DMClientUI
import DMInput
import SwiftUI
import UIKit

/// The key mapping screen's way of asking for a key on the iPad and iPhone (I-44): a view that, while it is active, is the
/// first responder and takes the presses of a hardware keyboard, tells the screen their wire codes (what `HardwareKeyboard`
/// would send for the same key, the keyboard layout setting counted) and passes nothing on.
@MainActor
func iosKeyCaptureProvider(stage: WindowStage) -> KeyCaptureProvider {
    { isActive, onKey in
        AnyView(IOSKeyCaptureView(isActive: isActive, wireCode: { stage.wireKeyCode(forHIDUsage: $0) }, onKey: onKey))
    }
}

/// The capture of "Identify Keyboard" (I-47): the keys as their wire codes, as they are, without telling `WindowStage` anything
/// about the keyboard (pressing ろ on that screen proves nothing about the keyboard).
func iosKeyboardIdentificationCaptureProvider() -> KeyCaptureProvider {
    { isActive, onKey in
        AnyView(IOSKeyCaptureView(isActive: isActive, wireCode: { HIDKeyMap.macKeyCode(forHIDUsage: $0) }, onKey: onKey))
    }
}

private struct IOSKeyCaptureView: UIViewRepresentable {
    let isActive: Bool
    let wireCode: (Int) -> UInt16?
    let onKey: (CapturedKey) -> Void

    func makeUIView(context: Context) -> CaptureView { CaptureView() }

    func updateUIView(_ view: CaptureView, context: Context) {
        view.wireCode = wireCode
        view.onKey = onKey
        view.setActive(isActive)
    }

    final class CaptureView: UIView {
        var wireCode: (Int) -> UInt16? = { _ in nil }
        var onKey: (CapturedKey) -> Void = { _ in }
        private var isActive = false

        override var canBecomeFirstResponder: Bool { true }

        func setActive(_ isActive: Bool) {
            self.isActive = isActive
            if isActive, window != nil, !isFirstResponder { becomeFirstResponder() }
            if !isActive, isFirstResponder { resignFirstResponder() }
        }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if isActive, window != nil { becomeFirstResponder() }
        }

        override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            var unhandled: Set<UIPress> = []
            for press in presses {
                guard isActive, let key = press.key, let code = wireCode(key.keyCode.rawValue) else {
                    unhandled.insert(press)
                    continue
                }
                // A modifier key (and Caps Lock) is told as the key it is: the screen says it cannot be mapped when it asks for the
                // key to map, and lets it go when it asks for the key to send (it prepares the key that comes with it).
                let isModifier = ModifierKey.mask(forKeyCode: code) != nil
                onKey(CapturedKey(keyCode: code, modifiers: isModifier ? 0 : HIDKeyMap.modifierFlags(fromUIKit: key.modifierFlags.rawValue)))
            }
            if !unhandled.isEmpty { super.pressesBegan(unhandled, with: event) }
        }

        override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {}

        override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {}
    }
}
