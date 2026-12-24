#if DEBUG
import DMClient
import DMProtocol
import UIKit

/// UI-test fixtures exercise the real picture coordinator without a server or external sharing service.
@MainActor enum WindowPictureProbe {
    struct Failure: Error { let message: String }
    private static func check(_ condition: Bool, _ message: String) throws {
        if !condition { throw Failure(message: message) }
    }
    private static func wait(_ condition: () -> Bool) async throws {
        for _ in 0..<300 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        throw Failure(message: "completion did not arrive")
    }

    static func makeFile(invalid: Bool = false) throws -> URL {
        let directory = FileManager.default.temporaryDirectory.appending(path: "DeskMelt/Incoming/\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let url = directory.appending(path: "Screenshot.png")
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let data = invalid ? Data([1, 2, 3]) : UIGraphicsImageRenderer(size: CGSize(width: 2048, height: 1024), format: format).pngData { context in
            UIColor.systemBlue.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 2048, height: 1024))
            UIColor.systemYellow.setFill()
            context.fill(CGRect(x: 256, y: 128, width: 512, height: 512))
        }
        try data.write(to: url)
        return url
    }

    static func verifyExport(source: URL, urls: [URL]) {
        guard DemoWindow.isRequested, ProcessInfo.processInfo.arguments.contains("-DMPictureSaveProbe") else { return }
        guard let saved = urls.first else { DemoInputLog.shared.note("picture export returned no URL"); return }
        guard saved != source else { DemoInputLog.shared.note("picture export returned source URL"); return }
        let scoped = saved.startAccessingSecurityScopedResource()
        defer { if scoped { saved.stopAccessingSecurityScopedResource() } }
        do {
            let expected = try Data(contentsOf: source)
            let actual = try Data(contentsOf: saved)
            try check(expected == actual, "Files export changed PNG bytes")
            // This option runs only in the dedicated synthetic-image test; remove its exported copy as well.
            try FileManager.default.removeItem(at: saved)
            DemoInputLog.shared.note("picture export bytes matched and cleaned")
        } catch { DemoInputLog.shared.note("picture export FAILED: \(error)") }
    }

    static func run(_ menus: StageMenuModel) async throws {
        guard let surface = menus.stage.current,
              let other = menus.stage.surfaces.first(where: { $0 !== surface }) else { throw Failure(message: "missing demo windows") }
        let original = surface.onScreenshotRequest
        defer { surface.onScreenshotRequest = original }
        let model = WindowPictureModel()
        defer { model.cancel(); model.finishPresentation() }
        var callbacks: [(Result<URL, ScreenshotError>) -> Void] = []
        surface.onScreenshotRequest = { callbacks.append($0) }
        var ready = 0
        func take() { model.take(from: surface, isValid: { true }, ready: { _ in ready += 1 }) }
        take()
        take()
        try check(callbacks.count == 1, "a second request was accepted")
        let incoming = try makeFile()
        let bytes = try Data(contentsOf: incoming)
        callbacks.removeFirst()(.success(incoming))
        try await wait { model.picture != nil }
        let picture = model.picture!
        try check(try Data(contentsOf: picture.url) == bytes, "PNG bytes changed")
        try check(picture.width == 2048 && picture.height == 1024, "original dimensions changed")
        try check((UIImage(data: picture.preview)?.size.width ?? 0) == 1600, "preview was not downsampled")
        try check(!FileManager.default.fileExists(atPath: incoming.deletingLastPathComponent().path) && ready == 1, "incoming file was not collected")
        model.finishPresentation()
        try await wait { !FileManager.default.fileExists(atPath: picture.url.path) }

        // Cancelling A must not discard B or publish A's late response.
        take()
        let oldCallback = callbacks.removeFirst()
        model.cancel()
        take()
        let newID = model.pending
        let late = try makeFile()
        oldCallback(.success(late))
        try check(model.pending == newID && model.picture == nil && ready == 1, "late A changed B")
        try await wait { !FileManager.default.fileExists(atPath: late.path) }
        callbacks.removeFirst()(.failure(.timedOut))
        try check(model.error == ScreenshotError.timedOut.message && model.pending == nil, "timeout not reported")
        model.error = nil

        for error in [ScreenshotError.unsupported, .failed("cancelled"), .failed("disconnected")] {
            take()
            callbacks.removeFirst()(.failure(error))
            try check(model.error == error.message && model.pending == nil, "request error not reported")
            model.error = nil
        }
        take()
        let invalid = try makeFile(invalid: true)
        callbacks.removeFirst()(.success(invalid))
        try await wait { model.pending == nil }
        try check(model.error != nil && model.picture == nil, "invalid PNG accepted")
        try check(!FileManager.default.fileExists(atPath: invalid.path), "invalid PNG leaked")
        model.error = nil

        // A captured native command must not replace an active preview or navigate behind it.
        func commands(_ elements: [UIMenuElement]) -> [UICommand] {
            elements.flatMap { element in
                if let menu = element as? UIMenu { return commands(menu.children) }
                return (element as? UICommand).map { [$0] } ?? []
            }
        }
        func presentationIsReady() -> Bool {
            UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).contains { window in
                guard let presented = window.rootViewController?.presentedViewController else { return false }
                return presented.viewIfLoaded?.window != nil && !presented.isBeingPresented && !presented.isBeingDismissed
            }
        }
        let captured = menus.snapshot()
        let native = commands(menus.nativeElements(menus.entries(in: captured), snapshot: captured))
        menus.perform(.picture, in: captured)
        callbacks.removeFirst()(.success(try makeFile()))
        try await wait { menus.pictures.picture != nil }
        try await wait(presentationIsReady)
        let presented = menus.pictures.picture!
        let sheetID = menus.sheet?.id
        for action in [StageMenuAction.settings, .servers] {
            let entry = menus.entries(in: captured).first { $0.action == action }
            try check(entry?.isEnabled == false, "preview left navigation enabled: \(action)")
            let command = native.first { ($0.propertyList as? [String: String])?["action"] == action.key }!
            menus.validate(command)
            try check(command.attributes.contains(.disabled), "captured command remained enabled")
            menus.perform(action, in: captured)
            menus.perform(command)
            try check(menus.sheet?.id == sheetID && menus.stage.isPresented, "navigation replaced the preview")
            try check(FileManager.default.fileExists(atPath: presented.url.path), "source released while preview was active")
        }
        // An external stage exit must close the preview; dismissal owns final file cleanup.
        menus.stage.isPresented = false
        try check(menus.sheet == nil, "preview stayed over the server list")
        try await wait { menus.pictures.picture == nil && !FileManager.default.fileExists(atPath: presented.url.path) }
        menus.stage.isPresented = true
        menus.perform(.picture, in: menus.snapshot())
        try check(menus.pictures.pending != nil, "dismissed preview blocked the next request")
        callbacks.removeFirst()(.success(try makeFile()))
        try await wait { menus.pictures.picture != nil }
        try await wait(presentationIsReady)
        let replacement = menus.pictures.picture!
        menus.sheet = nil
        try await wait { menus.pictures.picture == nil && !FileManager.default.fileExists(atPath: replacement.url.path) }

        // Real menu snapshots and surface lifecycle invalidate asynchronous work.
        menus.perform(.picture, in: menus.snapshot())
        try check(menus.pictures.pending != nil, "menu did not request a picture")
        menus.stage.show(other)
        try check(menus.pictures.pending == nil, "window switch did not cancel")
        let switched = try makeFile()
        callbacks.removeFirst()(.success(switched))
        try await wait { !FileManager.default.fileExists(atPath: switched.path) }
        try check(menus.sheet == nil, "late picture opened over another window")
        menus.stage.show(surface)
        menus.perform(.picture, in: menus.snapshot())
        let started = StreamStarted(streamID: surface.streamID, window: surface.remoteWindow,
                                    encoding: EncodingProfile(codec: .hevc, lowLatency: true, scale: .oneX, maxFrameRate: 60))
        surface.rebind(to: started)
        try check(menus.pictures.pending == nil, "same-ID rebind did not cancel")
        callbacks.removeFirst()(.failure(.timedOut))
        try check(menus.pictures.error == nil, "old-stream error appeared after rebind")
        menus.perform(.picture, in: menus.snapshot())
        menus.stage.isPresented = false
        try check(menus.pictures.pending == nil, "list navigation did not cancel")
        callbacks.removeFirst()(.failure(.unsupported))
        menus.stage.isPresented = true
        menus.perform(.picture, in: menus.snapshot())
        surface.close()
        try check(menus.pictures.pending == nil, "close did not cancel")
        callbacks.removeFirst()(.failure(.unsupported))
    }
}
#endif
