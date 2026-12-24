import AppKit
import DMProtocol

/// Sends this Mac's clipboard to connected clients when it changes, and applies clipboards received from them.
@MainActor
final class ServerClipboard {
    static let shared = ServerClipboard()
    private static let pollInterval: TimeInterval = 0.5

    private var lastSeenChangeCount = PasteboardBridge.changeCount
    /// The last contents sent to clients or written for one. A client on this very Mac writes what it receives into the
    /// pasteboard watched here, which a change count cannot tell from a copy by the user; the contents can. Without
    /// this the two would pass the same clipboard back and forth for ever.
    private var lastContent: ClipboardContent?
    private var timer: Timer?

    /// Starts watching; `send` broadcasts to every connected client. Only the change count is polled;
    /// the contents are read once per change and only while `hasClients` is true.
    func start(hasClients: @escaping @MainActor () -> Bool, send: @escaping @MainActor (ClipboardContent) -> Void) {
        timer = Timer.scheduledTimer(withTimeInterval: Self.pollInterval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, PasteboardBridge.changeCount != self.lastSeenChangeCount else { return }
                self.lastSeenChangeCount = PasteboardBridge.changeCount
                guard hasClients(), let content = PasteboardBridge.read(), content != self.lastContent else { return }
                self.lastContent = content
                send(content)
            }
        }
    }

    /// Writes a client's clipboard without sending it back.
    func apply(_ content: ClipboardContent) {
        lastContent = content
        lastSeenChangeCount = PasteboardBridge.write(content)
    }
}
