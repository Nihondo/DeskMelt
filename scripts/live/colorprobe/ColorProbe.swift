// A window of color patches for color checks of a stream (W-20, scripts/live/color_probe_check.py): built and started on
// the Mac server by the check, closed by it or at its deadline. The patches are sRGB, 4 × 3 of 120 × 120 pt, in the
// order of `PATCHES` in the check.
import AppKit

let arguments = CommandLine.arguments
func value(_ name: String) -> String? { arguments.firstIndex(of: name).flatMap { $0 + 1 < arguments.count ? arguments[$0 + 1] : nil } }
let title = value("--title") ?? "DeskMelt Color Probe"
let deadline = TimeInterval(value("--deadline") ?? "") ?? 300
let patches: [(Int, Int, Int)] = (value("--patches") ?? "").split(separator: ";").compactMap {
    let parts = $0.split(separator: ",").compactMap { Int($0) }
    return parts.count == 3 ? (parts[0], parts[1], parts[2]) : nil
}

/// --clicks <file>: every mouse-down's place in the content (points from the top left), one line each.
let clickLog = value("--clicks")

final class PatchView: NSView {
    override var isFlipped: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) {
        guard let clickLog else { return }
        let point = convert(event.locationInWindow, from: nil)
        let line = "\(Int(point.x.rounded())) \(Int(point.y.rounded()))\n"
        if let handle = FileHandle(forWritingAtPath: clickLog) {
            handle.seekToEndOfFile()
            handle.write(Data(line.utf8))
            handle.closeFile()
        } else {
            FileManager.default.createFile(atPath: clickLog, contents: Data(line.utf8))
        }
    }
    override func draw(_ dirtyRect: NSRect) {
        for (index, (r, g, b)) in patches.enumerated() {
            NSColor(srgbRed: CGFloat(r) / 255, green: CGFloat(g) / 255, blue: CGFloat(b) / 255, alpha: 1).setFill()
            NSRect(x: (index % 4) * 120, y: (index / 4) * 120, width: 120, height: 120).fill()
        }
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 480, height: 360), styleMask: [.titled, .closable],
                      backing: .buffered, defer: false)
window.title = title
window.contentView = PatchView(frame: NSRect(x: 0, y: 0, width: 480, height: 360))
window.makeKeyAndOrderFront(nil)
// --overhang right|left|bottom: half of the content past that edge of the screen (M-24: what a server draws of a window
// that is partly off screen). --overhang-after <seconds> moves it there only after that long (a stream already open).
func overhang(_ edge: String) {
    guard let screen = window.screen ?? NSScreen.main else { return }
    let area = screen.frame
    var frame = window.frame
    switch edge {
    case "left": frame.origin.x = area.minX - frame.width / 2
    case "bottom": frame.origin.y = area.minY - 180
    default: frame.origin.x = area.maxX - frame.width / 2
    }
    if edge != "bottom" { frame.origin.y = area.midY - frame.height / 2 }
    window.setFrame(frame, display: true)
}
if let edge = value("--overhang") {
    if let delay = value("--overhang-after").flatMap(Double.init) {
        Timer.scheduledTimer(withTimeInterval: delay, repeats: false) { _ in MainActor.assumeIsolated { overhang(edge) } }
    } else {
        overhang(edge)
    }
}
app.activate(ignoringOtherApps: true)
Timer.scheduledTimer(withTimeInterval: deadline, repeats: false) { _ in exit(0) }
app.run()
