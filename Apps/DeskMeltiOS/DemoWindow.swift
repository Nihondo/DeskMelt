#if DEBUG
import DMClient
import DMFileTransfer
import DMInput
import DMProtocol
import Observation
import SwiftUI
import UIKit

/// A remote window without a server (black video) for UI tests: `-DMDemoWindow`. The input it would send is listed
/// in a label the tests read.
enum DemoWindow {
    static var isRequested: Bool { ProcessInfo.processInfo.arguments.contains("-DMDemoWindow") }

    @MainActor
    static func present(on stage: WindowStage, settings: ClientSettings) {
        // Keep a device unlocked while its UI test is running, including pauses between input sequences.
        UIApplication.shared.isIdleTimerDisabled = true
        // The key palette starts from the built-in presets, on the text bar, unfolded where it first appears, every time, so
        // that a test is not changed by what one before chose.
        settings.keyPaletteLibrary = KeyPaletteLibrary()
        settings.floatingKeyPalettePosition = FloatingKeyPalettePlacement.defaultPosition
        settings.isFloatingKeyPaletteCollapsed = false
        if ProcessInfo.processInfo.arguments.contains("-DMPasteTest") {
            UIPasteboard.general.string = "DeskMelt paste probe"
        }
        // The windows come from the server inside the app then.
        if DemoServer.isRequested { return }
        let window = WindowInfo(windowID: 1, processID: 1, bundleID: "com.apple.TextEdit", appName: "TextEdit", title: "Demo",
                                frame: CGRect(x: 0, y: 0, width: 1400, height: 1000), closeButtonOrigin: CGPoint(x: 18, y: 18))
        let started = StreamStarted(streamID: 1, window: window,
                                    encoding: EncodingProfile(codec: .hevc, lowLatency: true, scale: .oneX, maxFrameRate: 60))
        let surface = RemoteSurface(started: started, hostName: "Demo", hostKey: "demo:0", stage: stage,
                                    sizeMode: settings.windowSizeMode)
        surface.onInput = { DemoInputLog.shared.record($0) }
        surface.onCloseRemote = { DemoInputLog.shared.note("close remote 1") }
        if ProcessInfo.processInfo.arguments.contains("-DMFileTransferTest") {
            surface.onFileDrop = { [weak surface] urls, position in
                let pos = String(format: "(%.2f, %.2f)", position.x, position.y)
                DemoInputLog.shared.note("drop \(urls.count) @ \(pos)")
                surface?.showTransfer(FileTransferUpdate(
                    transferID: 1, direction: .sending, purpose: .drop(streamID: 1, position: position),
                    name: urls.first?.lastPathComponent ?? "File", itemCount: urls.count,
                    totalBytes: 1000, doneBytes: 400, phase: .transferring))
                surface?.finishFileDrop(urls)
            }
            surface.onCancelTransfer = { [weak surface] id in
                DemoInputLog.shared.note("cancel transfer \(id)")
                surface?.showTransfer(FileTransferUpdate(
                    transferID: id, direction: .sending,
                    purpose: .drop(streamID: 1, position: NormalizedPoint(x: 0.5, y: 0.5)),
                    name: "Transfer \(id)", itemCount: 1, totalBytes: 1000, doneBytes: 0, phase: .finished(.cancelled)))
            }
            if ProcessInfo.processInfo.arguments.contains("-DMFileTransferQueueDemo") {
                let drops: [(UInt32, String, FileTransferUpdate.Phase, UInt64)] = [
                    (1, "Report.pdf", .transferring, 450),
                    (2, "Archive.zip", .queued, 0),
                    (3, "Notes.txt", .queued, 0),
                    (4, "Slides.key", .queued, 0),
                ]
                for (id, name, phase, done) in drops {
                    surface.showTransfer(FileTransferUpdate(
                        transferID: id, direction: .sending,
                        purpose: .drop(streamID: 1, position: NormalizedPoint(x: 0.5, y: 0.5)),
                        name: name, itemCount: 1, totalBytes: 1000, doneBytes: done, phase: phase))
                }
            }
            if ProcessInfo.processInfo.arguments.contains("-DMFileTransferFailureDemo") {
                surface.showTransfer(FileTransferUpdate(
                    transferID: 0, direction: .sending,
                    purpose: .drop(streamID: 1, position: NormalizedPoint(x: 0.5, y: 0.5)),
                    name: "Denied.txt", itemCount: 1, totalBytes: 0, doneBytes: 0,
                    phase: .failed("This server does not accept files.")))
            }
        }
        if ProcessInfo.processInfo.arguments.contains("-DMPictureTest") {
            surface.onScreenshotRequest = { completion in
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(ProcessInfo.processInfo.arguments.contains("-DMPictureDelay") ? 8000 : 100))
                    if ProcessInfo.processInfo.arguments.contains("-DMPictureFailure") { completion(.failure(.timedOut)); return }
                    do { completion(.success(try WindowPictureProbe.makeFile())) }
                    catch { completion(.failure(.failed(error.localizedDescription))) }
                    DemoInputLog.shared.note("demo picture response")
                }
            }
        }
        surface.onResize = { [weak surface] size in
            DemoInputLog.shared.note("resize \(Int(size.width))x\(Int(size.height))")
            // A real server acknowledges a fit with WindowChanged. Without this the demo kept its original aspect
            // ratio, leaving letterboxes which rejected the UI test's tap near the bottom of the fitted window.
            guard let surface else { return }
            var window = surface.remoteWindow
            window.frame.size = size
            surface.apply(WindowChanged(streamID: surface.streamID, window: window, isMinimized: false))
        }
        surface.setStatisticsVisible(settings.showsStatistics)
        surface.setStatisticsCorner(settings.statisticsCorner)
        if ProcessInfo.processInfo.arguments.contains("-DMTextMode") { stage.keyInputMode = .text }
        if ProcessInfo.processInfo.arguments.contains("-DMSplitStage") { stage.isSplitRequested = true }
        // The on-screen game pad over the demo app (I-34).
        if ProcessInfo.processInfo.arguments.contains("-DMVirtualGamepad") {
            settings.keyPaletteLibrary.setShowsVirtualGamepad(true, forApp: "com.apple.TextEdit", appName: "TextEdit")
        }
        surface.present()
        stage.menus.install(menus, streamID: 1, owner: surface) { DemoInputLog.shared.record($0) }
        if ProcessInfo.processInfo.arguments.contains("-DMMenuTestWindows") {
            for (id, bundleID, appName, title, host) in [
                (UInt32(3), "com.apple.Terminal", "Terminal", "DemoTerminal", "other:0"),
                (UInt32(4), "com.apple.TextEdit", "TextEdit", "DemoOtherHost", "other:0"),
            ] {
                var window = window
                window.windowID = id
                window.bundleID = bundleID
                window.appName = appName
                window.title = title
                let extra = RemoteSurface(started: StreamStarted(streamID: id, window: window, encoding: started.encoding),
                                          hostName: "Other", hostKey: host, stage: stage, sizeMode: settings.windowSizeMode)
                extra.onInput = { DemoInputLog.shared.record($0) }
                extra.present()
            }
            var displayWindow = window
            displayWindow.windowID = WindowInfo.displayWindowID(index: 0)
            displayWindow.displayID = 1
            displayWindow.bundleID = nil
            displayWindow.appName = "Display"
            displayWindow.title = "DemoDisplay"
            displayWindow.closeButtonOrigin = nil
            let display = RemoteSurface(started: StreamStarted(streamID: 5, window: displayWindow, encoding: started.encoding),
                                        hostName: "Other", hostKey: "other:0", stage: stage, sizeMode: .keep)
            display.present()
            stage.show(surface)
        }
        // A dialog without a title bar of its own (an alert, a panel): it floats over its window.
        if ProcessInfo.processInfo.arguments.contains("-DMDemoDialog") {
            let dialogWindow = WindowInfo(windowID: 2, processID: 1, bundleID: "com.apple.TextEdit", appName: "TextEdit",
                                          title: "Font", frame: CGRect(x: 300, y: 200, width: 400, height: 300))
            let dialog = RemoteSurface(started: StreamStarted(streamID: 2, window: dialogWindow, encoding: started.encoding, parentStreamID: 1),
                                       hostName: "Demo", hostKey: "demo:0", stage: stage, sizeMode: settings.windowSizeMode)
            dialog.onCloseRemote = { DemoInputLog.shared.note("close remote 2") }
            dialog.attach(to: surface)
            dialog.present()
        }
        // A settings window whose stream starts late (Codex R12; `-DMDemoLateStagedDialog <seconds>`, 3 s by default):
        // while the stage is shown it comes up; after the user went back to the server list it waits there.
        if ProcessInfo.processInfo.arguments.contains("-DMDemoLateStagedDialog") {
            let delay = UserDefaults.standard.double(forKey: "DMDemoLateStagedDialog")
            Timer.scheduledTimer(withTimeInterval: delay > 0 ? delay : 3, repeats: false) { _ in
                MainActor.assumeIsolated {
                    let settingsWindow = WindowInfo(windowID: 7, processID: 1, bundleID: "com.apple.TextEdit", appName: "TextEdit",
                                                    title: "Late Settings", frame: CGRect(x: 300, y: 200, width: 500, height: 400),
                                                    closeButtonOrigin: CGPoint(x: 8, y: 8))
                    let child = RemoteSurface(started: StreamStarted(streamID: 7, window: settingsWindow, encoding: started.encoding,
                                                                     parentStreamID: 1),
                                              hostName: "Demo", hostKey: "demo:0", stage: stage, sizeMode: settings.windowSizeMode)
                    child.onInput = { DemoInputLog.shared.record($0) }
                    child.attach(to: surface)
                    child.present()
                    DemoInputLog.shared.note("late child presented")
                }
            }
        }
        // A settings window, with a title bar and its close button: it gets a stage of its own (`ChildStage`, I-60).
        if ProcessInfo.processInfo.arguments.contains("-DMDemoStagedDialog") {
            let settingsWindow = WindowInfo(windowID: 6, processID: 1, bundleID: "com.apple.TextEdit", appName: "TextEdit",
                                            title: "Settings", frame: CGRect(x: 300, y: 200, width: 500, height: 400),
                                            closeButtonOrigin: CGPoint(x: 8, y: 8))
            let child = RemoteSurface(started: StreamStarted(streamID: 6, window: settingsWindow, encoding: started.encoding, parentStreamID: 1),
                                      hostName: "Demo", hostKey: "demo:0", stage: stage, sizeMode: settings.windowSizeMode)
            child.onCloseRemote = { DemoInputLog.shared.note("close remote 6") }
            child.onInput = { DemoInputLog.shared.record($0) }
            child.attach(to: surface)
            child.present()
        }
        // The message of an administrator's window comes up over a window in use; Not Now removes it (W-136).
        if ProcessInfo.processInfo.arguments.contains("-DMDemoConsent") {
            surface.onStatusAction = { [weak surface] in surface?.showStatus(nil) }
            Timer.scheduledTimer(withTimeInterval: 1, repeats: false) { _ in
                MainActor.assumeIsolated { surface.showStatus(.elevatedWindowConsent) }
            }
        }
        // The software keyboard's own key that puts it away, which a simulator with a hardware keyboard does not show (W-136).
        if ProcessInfo.processInfo.arguments.contains("-DMDemoKeyboardAway") {
            var isDone = false
            NotificationCenter.default.addObserver(forName: UITextField.textDidBeginEditingNotification, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated {
                    guard !isDone else { return }
                    isDone = true
                    Timer.scheduledTimer(withTimeInterval: 2, repeats: false) { _ in
                        MainActor.assumeIsolated {
                            _ = UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
                            DemoInputLog.shared.note("keyboard away")
                        }
                    }
                }
            }
        }
        // Statistics change every second, as with a server.
        var tick = 0
        Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { _ in
            MainActor.assumeIsolated {
                tick += 1
                surface.setStatisticsVisible(settings.showsStatistics)
                surface.setStatisticsCorner(settings.statisticsCorner)
                surface.show(OverlayContent(client: OverlayContent.Line(label: "Client", text: "demo \(tick)"),
                                            summary: OverlayContent.Line(label: "Summary", text: "60 fps  19 ms"),
                                            isCompact: settings.statisticsStyle == .compact))
            }
        }
    }
}

extension DemoWindow {
    /// Menus like TextEdit's, without a server to refresh them.
    static let menus = [
        RemoteMenuItem(index: 1, title: "TextEdit", children: [
            RemoteMenuItem(index: 0, title: "About TextEdit"),
            RemoteMenuItem(index: 1, title: "", isSeparator: true),
            RemoteMenuItem(index: 2, title: "Quit TextEdit", keyEquivalent: "Q"),
        ]),
        RemoteMenuItem(index: 2, title: "File", children: [
            RemoteMenuItem(index: 0, title: "New", keyEquivalent: "N"),
            RemoteMenuItem(index: 1, title: "Open Recent", children: [RemoteMenuItem(index: 0, title: "Notes.rtf")]),
            RemoteMenuItem(index: 2, title: "", isSeparator: true),
            RemoteMenuItem(index: 3, title: "Save", keyEquivalent: "S"),
            RemoteMenuItem(index: 4, title: "Revert To", isEnabled: false, children: []),
        ]),
        RemoteMenuItem(index: 3, title: "Format", children: [
            RemoteMenuItem(index: 0, title: "Wrap to Window", isChecked: true),
        ]),
    ]
}

/// The demo window's input, shortened ("down left 1", "drag", "key 0 down"); repeats of the same entry are kept once.
@MainActor @Observable
final class DemoInputLog {
    static let shared = DemoInputLog()
    private(set) var entries: [String] = []

    func record(_ event: InputEvent) {
        append(Self.describe(event))
    }

    /// Chosen menu items ("menu File > Save"); refresh requests are left out.
    func record(_ message: ControlMessage) {
        guard case .pressMenuItem(_, let path) = message else { return }
        append("menu " + path.map(\.title).joined(separator: " > "))
    }

    /// `countsRepeats`: the same entry again is another one, for a test that counts them.
    func note(_ entry: String, countsRepeats: Bool = false) {
        append(entry, countsRepeats: countsRepeats)
    }

    private func append(_ entry: String, countsRepeats: Bool = false) {
        guard countsRepeats || entries.last != entry else { return }
        entries.append(entry)
        if entries.count > 30 { entries.removeFirst() }
    }

    private static func describe(_ event: InputEvent) -> String {
        switch event {
        case .mouseMove: "move"
        case .mouseDown(let button, _, let count, let modifiers): "down \(button) \(count)" + symbols(modifiers)
        case .mouseUp(let button, _, let count, _): "up \(button) \(count)"
        case .mouseDrag: "drag"
        // A notch of a wheel (the key palette's mouse actions): "wheel 1 0" is up one notch.
        case .scroll(let scroll) where !scroll.isContinuous: "wheel \(scroll.deltaY) \(scroll.deltaX)"
        case .scroll(let scroll): scroll.momentumPhase == 0 ? "scroll \(scroll.scrollPhase)" : "scroll m\(scroll.momentumPhase)"
        case .key(let keyCode, let isDown, let isRepeat, let modifiers):
            "key \(keyCode) \(isDown ? "down" : "up")\(isRepeat ? " repeat" : "")" + symbols(modifiers)
        case .flagsChanged(let keyCode, let modifiers): "flags \(keyCode)" + symbols(modifiers)
        case .text(let text): "text \(text)"
        }
    }

    /// " ⌃⇧" for the modifiers held, nothing when there are none.
    private static func symbols(_ modifiers: UInt64) -> String {
        let held = KeyPaletteModifier.all(in: modifiers).map(\.symbol).joined()
        return held.isEmpty ? "" : " " + held
    }
}

struct DemoInputLogView: View {
    var body: some View {
        if DemoWindow.isRequested {
            Text(DemoInputLog.shared.entries.joined(separator: ", "))
                .font(.caption2)
                .foregroundStyle(.yellow)
                .lineLimit(2)
                .allowsHitTesting(false)
                .accessibilityIdentifier("InputLog")
        }
    }
}
#else
enum DemoWindow {
    static let isRequested = false
}
#endif
