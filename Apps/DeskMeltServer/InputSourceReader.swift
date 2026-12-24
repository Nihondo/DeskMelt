import Carbon
import Foundation
import os

/// Reads whether Japanese input is on, for the 半角/全角 key (G-62): the server sends 英数 when it is and かな when it is
/// not, so the key flips the real state however it got there (⌃Space, another client, a person at the server).
///
/// The reading is `TISCopyCurrentKeyboardInputSource`, taken when the key is pressed. A change notification is not kept
/// instead: one change comes as several notifications, and ⌃Space flickers through the other source for a few
/// milliseconds (`docs/tests/ime-phase0-20261122`, 0-4b). TIS belongs to the main thread, so the input queue asks the main
/// queue and waits a little; when no answer comes, the caller falls back on what it remembers.
enum InputSourceReader {
    /// How long the input queue waits for the main queue. A busy main thread must not hold back the keys behind it.
    static let timeout: TimeInterval = 0.3

    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "input")

    /// Whether a source is Japanese input that is on: an input mode (of an input method such as Kotoeri) that is not its
    /// Roman mode. A keyboard layout (`com.apple.keylayout.ABC`) is off. Measured: Kotoeri's Japanese mode is
    /// `com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese` with mode `com.apple.inputmethod.Japanese`.
    static func isJapaneseInputOn(isInputMode: Bool, sourceID: String, modeID: String?) -> Bool {
        guard isInputMode else { return false }
        return !sourceID.hasSuffix(".Roman") && !(modeID?.hasSuffix(".Roman") ?? false)
    }

    /// Whether Japanese input is on now, or nil when the main queue did not answer in time or TIS had no source.
    /// Called on the input queue, never on the main thread.
    static func isInputMethodOn() -> Bool? {
        if Thread.isMainThread { return readOnMainThread() }
        let answer = OSAllocatedUnfairLock<Bool?>(initialState: nil)
        let done = DispatchSemaphore(value: 0)
        DispatchQueue.main.async {
            answer.withLock { $0 = readOnMainThread() }
            done.signal()
        }
        guard done.wait(timeout: .now() + timeout) == .success else {
            logger.notice("the input source was not read in \(Int(timeout * 1000)) ms: the key goes by what was sent last")
            return nil
        }
        return answer.withLock { $0 }
    }

    private static func readOnMainThread() -> Bool? {
        guard let current = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue() else { return nil }
        func string(_ key: CFString) -> String? {
            guard let raw = TISGetInputSourceProperty(current, key) else { return nil }
            return Unmanaged<CFString>.fromOpaque(raw).takeUnretainedValue() as String
        }
        guard let sourceID = string(kTISPropertyInputSourceID) else { return nil }
        let isInputMode = string(kTISPropertyInputSourceType) == (kTISTypeKeyboardInputMode as String)
        return isJapaneseInputOn(isInputMode: isInputMode, sourceID: sourceID, modeID: string(kTISPropertyInputModeID))
    }
}
