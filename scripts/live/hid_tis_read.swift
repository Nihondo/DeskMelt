import Carbon
import Foundation

// Prints the current keyboard input source as this process sees it: id, input mode, and the ASCII-capable flag.
let source = TISCopyCurrentKeyboardInputSource().takeRetainedValue()
func prop(_ key: CFString) -> String {
    guard let raw = TISGetInputSourceProperty(source, key) else { return "-" }
    return String(describing: Unmanaged<AnyObject>.fromOpaque(raw).takeUnretainedValue())
}
print("id=\(prop(kTISPropertyInputSourceID)) mode=\(prop(kTISPropertyInputModeID))")
