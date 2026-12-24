import Carbon
import Foundation

// Prints "<ms since start> <input source id>" at the start and at every change, for the given number of seconds.
let seconds = CommandLine.arguments.count > 1 ? Double(CommandLine.arguments[1]) ?? 60 : 60
let start = Date()
var last = ""
func current() -> String {
    let source = TISCopyCurrentKeyboardInputSource().takeRetainedValue()
    guard let raw = TISGetInputSourceProperty(source, kTISPropertyInputSourceID) else { return "-" }
    return String(describing: Unmanaged<AnyObject>.fromOpaque(raw).takeUnretainedValue())
}
while Date().timeIntervalSince(start) < seconds {
    let now = current()
    if now != last {
        print(String(format: "%7.0f %@", Date().timeIntervalSince(start) * 1000, now))
        fflush(stdout)
        last = now
    }
    // TIS only follows the input source while a run loop runs: a plain sleep reads a value that never changes.
    RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.05))
}
print(String(format: "%7.0f end", Date().timeIntervalSince(start) * 1000))
