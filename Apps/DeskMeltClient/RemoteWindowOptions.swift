import AppKit
import DMClient
import DMLocalization
import DMProtocol
import Observation

/// What the Remote menu shows about the key remote window: whether it is pinned on top and ghosted while inactive.
/// The menu does not observe `NSWindow`, so the key controller publishes its state here.
@MainActor @Observable
final class RemoteWindowOptions {
    static let shared = RemoteWindowOptions()

    /// The remote window that was key last, while it is open. A Dock proxy's menu is used while DeskMelt is inactive
    /// (opening it deactivates DeskMelt), when no window is key; its commands act on this one.
    private(set) weak var lastKeyWindow: RemoteWindowController?
    private(set) var hasKeyRemoteWindow = false
    private(set) var isPinned = false
    private(set) var isGhosted = false
    private(set) var isLocalInput = false

    /// Made at launch (`AppDelegate`), so that a change of the faded opacity in Settings reaches windows that have not been
    /// key yet.
    private init() {
        NotificationCenter.default.addObserver(forName: ClientSettings.ghostedWindowOpacityDidChange, object: nil,
                                               queue: .main) { _ in
            MainActor.assumeIsolated { Self.applyToOpenWindows() }
        }
    }

    private static func applyToOpenWindows() {
        for window in NSApp.windows { (window.windowController as? RemoteWindowController)?.applyOptions() }
    }

    func becameKey(_ controller: RemoteWindowController) {
        lastKeyWindow = controller
        publish(from: controller)
    }

    func closed(_ controller: RemoteWindowController) {
        if lastKeyWindow === controller { lastKeyWindow = nil }
    }

    func publish(from controller: RemoteWindowController?) {
        hasKeyRemoteWindow = controller != nil
        isPinned = controller?.isPinned ?? false
        isGhosted = controller?.isGhostedWhenInactive ?? false
        isLocalInput = controller?.isLocalInputEnabled ?? false
    }
}

extension RemoteWindowController {
    /// Alpha of a ghosted window that is not key (Settings › Faded Window Opacity).
    private static var ghostAlpha: CGFloat { CGFloat(ClientSettings.shared.ghostedWindowOpacity) }

    /// Keeps the window above other apps' windows, for logs, builds and renders watched from a corner.
    func setPinned(_ isPinned: Bool) {
        self.isPinned = isPinned
        applyOptions()
        publishIfKey()
    }

    /// Draws the window translucent while another window (or app) is key.
    func setGhostedWhenInactive(_ isGhosted: Bool) {
        isGhostedWhenInactive = isGhosted
        applyOptions()
        publishIfKey()
    }

    /// Types with this Mac's input method instead of the remote machine's (`LocalInputMethod.swift`). The server reports
    /// the remote caret meanwhile, so that the text being composed appears there.
    func setLocalInput(_ isEnabled: Bool) {
        isLocalInputEnabled = isEnabled
        contentView.isLocalInputEnabled = isEnabled
        onCaretTracking?(isEnabled)
        if !isEnabled { contentView.remoteCaret = nil }
        applyLocalInputPolicy()
        if isEnabled { window?.makeFirstResponder(contentView) }
        publishIfKey()
    }

    /// Tells the key taps which keys the local input method takes, while this window is key.
    func applyLocalInputPolicy() {
        guard isKey else { return }
        let view = contentView
        KeyboardForwarder.shared.localInputTakes = isLocalInputEnabled
            ? { [weak view] keyCode, modifiers in view?.takesKeyForLocalInput(keyCode: keyCode, modifiers: modifiers) ?? false }
            : nil
    }

    /// Sets level and alpha on this window and its dialogs, which must stay above it.
    func applyOptions() {
        let owner = windowOptionsOwner
        guard let window = owner.window else { return }
        let windows = Self.windowGroup(window)
        let level: NSWindow.Level = owner.isPinned ? .floating : .normal
        let alpha = owner.isGhostedWhenInactive && !windows.contains(where: { $0.isKeyWindow }) ? Self.ghostAlpha : 1
        for target in windows {
            target.level = level
            target.alphaValue = alpha
        }
    }

    private static func windowGroup(_ window: NSWindow) -> [NSWindow] {
        [window] + (window.childWindows ?? []).flatMap { windowGroup($0) }
    }

    private func publishIfKey() {
        if isKey { RemoteWindowOptions.shared.publish(from: self) }
    }

    // MARK: Window picture

    /// Puts a lossless picture of the remote window on the pasteboard as PNG.
    func copyScreenshot() {
        takeScreenshot { data, _ in
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setData(data, forType: .png)
        }
    }

    /// Saves a lossless picture of the remote window as PNG in the Pictures folder, named after the window and the time.
    func saveScreenshot() {
        takeScreenshot { [weak self] data, window in
            guard let self else { return }
            guard let folder = FileManager.default.urls(for: .picturesDirectory, in: .userDomainMask).first else {
                return showScreenshotFailure(L10n.text("The Pictures folder was not found."))
            }
            let formatter = DateFormatter()
            formatter.locale = Locale(identifier: "en_US_POSIX")
            formatter.dateFormat = "yyyy-MM-dd HHmmss"
            let name = (window.title.isEmpty ? window.appName : window.title)
                .replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: ":", with: "-")
            let url = folder.appendingPathComponent("DeskMelt \(name) \(formatter.string(from: Date())).png")
            do {
                try data.write(to: url, options: .withoutOverwriting)
            } catch {
                showScreenshotFailure(error.localizedDescription)
            }
        }
    }

    /// Asks the server for the picture (protocol 17), reads it and hands over its bytes.
    private func takeScreenshot(_ use: @escaping (Data, WindowInfo) -> Void) {
        guard let onScreenshotRequest else { return showScreenshotFailure(ScreenshotError.unsupported.message) }
        onScreenshotRequest { [weak self] result in
            guard let self else { return }
            switch result {
            case .failure(let error):
                showScreenshotFailure(error.message)
            case .success(let url):
                defer { Self.removeReceived(url) }
                guard let data = try? Data(contentsOf: url) else {
                    return showScreenshotFailure(L10n.text("The picture did not arrive."))
                }
                use(data, remoteWindow)
                NSSound(named: "Glass")?.play()
            }
        }
    }

    /// The staging folder of the transfer goes with its file (leftovers of other transfers are removed after a day).
    private static func removeReceived(_ url: URL) {
        let folder = url.deletingLastPathComponent()
        let isOwnFolder = folder.deletingLastPathComponent().lastPathComponent == "Incoming"
        try? FileManager.default.removeItem(at: isOwnFolder ? folder : url)
    }

    private func showScreenshotFailure(_ reason: String) {
        let alert = NSAlert()
        alert.messageText = L10n.text("The window picture could not be taken.")
        alert.informativeText = reason
        if let window { alert.beginSheetModal(for: window) } else { alert.runModal() }
    }
}
