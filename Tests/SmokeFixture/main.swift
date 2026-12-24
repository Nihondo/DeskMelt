import AppKit
import Foundation

final class InputView: NSView {
    let resultURL: URL
    init(resultURL: URL) {
        self.resultURL = resultURL
        super.init(frame: NSRect(x: 0, y: 0, width: 400, height: 240))
        wantsLayer = true
        layer?.backgroundColor = NSColor.systemBlue.cgColor
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }
    override var acceptsFirstResponder: Bool { true }
    override func keyDown(with event: NSEvent) {
        if event.keyCode == 0 { try? Data("received".utf8).write(to: resultURL, options: .atomic) }
    }
}

final class Delegate: NSObject, NSApplicationDelegate {
    private var window: NSWindow?
    func applicationDidFinishLaunching(_ notification: Notification) {
        guard CommandLine.arguments.count == 3 else { NSApp.terminate(nil); return }
        let view = InputView(resultURL: URL(fileURLWithPath: CommandLine.arguments[2]))
        let window = NSWindow(contentRect: view.frame, styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.title = CommandLine.arguments[1]
        window.isReleasedWhenClosed = false
        window.contentView = view
        window.center()
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(view)
        NSApp.activate(ignoringOtherApps: true)
        self.window = window
        let ready = URL(fileURLWithPath: CommandLine.arguments[2] + ".ready")
        try? Data(String(window.windowNumber).utf8).write(to: ready, options: .atomic)
    }
}

let app = NSApplication.shared
let delegate = Delegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
