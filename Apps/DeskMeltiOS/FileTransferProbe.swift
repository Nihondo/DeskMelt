#if DEBUG
import DMClient
import DMFileTransfer
import DMInput
import DMProtocol
import UIKit
import UniformTypeIdentifiers

/// UI-test fixtures exercise `UIDropInteraction`, `RemoteFileDrop`, `OutgoingFileStaging`, `RemoteSurface`, and child
/// dialog transfer forwarding through real production objects in Simulator.
@MainActor
enum FileTransferProbe {
    struct Failure: Error { let message: String }

    private static func check(_ condition: Bool, _ message: String) throws {
        if !condition { throw Failure(message: message) }
    }

    private static func wait(_ condition: () -> Bool) async throws {
        for _ in 0..<300 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        throw Failure(message: "condition did not finish in time")
    }

    static func run(_ menus: StageMenuModel) async throws {
        guard let surface = menus.stage.current else { throw Failure(message: "missing demo surface") }
        let originalDrop = surface.onFileDrop
        let originalCancel = surface.onCancelTransfer
        defer {
            surface.onFileDrop = originalDrop
            surface.onCancelTransfer = originalCancel
            surface.showTransfer(nil)
        }

        let workRoot = FileManager.default.temporaryDirectory.appending(path: "dm-ios-probe-\(UUID().uuidString)", directoryHint: .isDirectory)
        let dirA = workRoot.appending(path: "dirA", directoryHint: .isDirectory)
        let dirB = workRoot.appending(path: "dirB", directoryHint: .isDirectory)
        let folder = workRoot.appending(path: "Folder", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: dirA, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: dirB, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: workRoot) }

        let emptyFile = workRoot.appending(path: "empty.txt")
        let dupFileA = dirA.appending(path: "dup.txt")
        let dupFileB = dirB.appending(path: "dup.txt")
        let folderChild = folder.appending(path: "nested.bin")
        try Data().write(to: emptyFile)
        try Data("alpha".utf8).write(to: dupFileA)
        try Data("beta".utf8).write(to: dupFileB)
        try Data([9, 8, 7, 6]).write(to: folderChild)

        // 1. Plain text snippets & web links are rejected; file representations are accepted.
        let textProvider = NSItemProvider(object: "selected text" as NSString)
        let linkProvider = NSItemProvider(object: URL(string: "https://example.com")! as NSURL)
        let emptyProvider = NSItemProvider(contentsOf: emptyFile)!
        let dupProviderA = NSItemProvider(contentsOf: dupFileA)!
        let dupProviderB = NSItemProvider(contentsOf: dupFileB)!
        let folderProvider = NSItemProvider(contentsOf: folder)!

        try check(!FileDropFilter.accepts(typeIdentifiers: textProvider.registeredTypeIdentifiers, suggestedName: textProvider.suggestedName),
                  "plain text snippet must be rejected")
        try check(!FileDropFilter.accepts(typeIdentifiers: linkProvider.registeredTypeIdentifiers, suggestedName: linkProvider.suggestedName),
                  "web URL must be rejected")
        try check(FileDropFilter.accepts(typeIdentifiers: emptyProvider.registeredTypeIdentifiers, suggestedName: emptyProvider.suggestedName),
                  "file provider must be accepted")
        try check(FileDropFilter.accepts(typeIdentifiers: folderProvider.registeredTypeIdentifiers, suggestedName: folderProvider.suggestedName),
                  "folder provider must be accepted")

        // 2. Drop interaction delegates reject when `onFileDrop == nil`, and accept when wired.
        surface.onFileDrop = nil
        let interaction = UIDropInteraction(delegate: surface.canvas)
        let deniedSession = ProbeDropSession(items: [UIDragItem(itemProvider: emptyProvider)], location: CGPoint(x: 100, y: 100))
        try check(!surface.canvas.dropInteraction(interaction, canHandle: deniedSession), "must refuse drop without handler")
        try check(surface.canvas.dropInteraction(interaction, sessionDidUpdate: deniedSession).operation == .cancel,
                  "must propose .cancel without handler")

        var receivedDrops: [(urls: [URL], position: NormalizedPoint)] = []
        surface.onFileDrop = { urls, position in
            receivedDrops.append((urls, position))
        }

        let textOnlySession = ProbeDropSession(items: [UIDragItem(itemProvider: textProvider)], location: CGPoint(x: 100, y: 100))
        try check(!surface.canvas.dropInteraction(interaction, canHandle: textOnlySession), "must ignore text-only drag")

        let videoCenter = surface.canvas.convert(
            CGPoint(x: surface.canvas.videoView.videoRect.midX, y: surface.canvas.videoView.videoRect.midY),
            from: surface.canvas.videoView
        )
        let dropSession = ProbeDropSession(
            items: [
                UIDragItem(itemProvider: emptyProvider),
                UIDragItem(itemProvider: dupProviderA),
                UIDragItem(itemProvider: dupProviderB),
                UIDragItem(itemProvider: folderProvider),
            ],
            location: videoCenter
        )
        try check(surface.canvas.dropInteraction(interaction, canHandle: dropSession), "must accept file drop")
        surface.canvas.dropInteraction(interaction, sessionDidEnter: dropSession)
        try check(surface.isDropTargeted, "enter must highlight target")
        try check(surface.canvas.dropInteraction(interaction, sessionDidUpdate: dropSession).operation == .copy, "must propose .copy")
        surface.canvas.dropInteraction(interaction, performDrop: dropSession)
        try check(!surface.isDropTargeted, "performDrop must clear target highlight")

        try await wait { receivedDrops.count == 1 }
        let drop = receivedDrops[0]
        try check(drop.urls.count == 4, "all 4 dropped items must be staged (got \(drop.urls.count))")
        try check(abs(drop.position.x - 0.5) < 0.05 && abs(drop.position.y - 0.5) < 0.05,
                  "drop position must map near center, got \(drop.position)")

        // Remove original sources to prove staged copies are independent of external temp lifetimes!
        try FileManager.default.removeItem(at: emptyFile)
        try FileManager.default.removeItem(at: dupFileA)
        try FileManager.default.removeItem(at: dupFileB)
        try FileManager.default.removeItem(at: folder)

        let manifest = try FileManifest.build(urls: drop.urls)
        let summary = manifest.items.map { "\($0.relativePath)=\($0.kind):\($0.size)" }.joined(separator: ";")
        try check(manifest.items.contains { $0.relativePath == "empty.txt" && $0.size == 0 }, "empty file missing (\(summary))")
        let dupNames = Set(manifest.items.filter { $0.relativePath == "dup.txt" || $0.relativePath == "dup 2.txt" }.map(\.relativePath))
        try check(dupNames == ["dup.txt", "dup 2.txt"], "duplicate rename missing: \(dupNames) (\(summary))")
        try check(manifest.items.contains { $0.relativePath == "Folder/nested.bin" && $0.size == 4 }, "folder child missing (\(summary))")

        // 3. Picked file sending through `sendPickedFiles` works at center (0.5, 0.5).
        let picked = workRoot.appending(path: "picked.txt")
        try Data("picked".utf8).write(to: picked)
        surface.sendPickedFiles([picked])
        try await wait { receivedDrops.count == 2 }
        try check(receivedDrops[1].urls.count == 1 && receivedDrops[1].position == NormalizedPoint(x: 0.5, y: 0.5),
                  "picked files must target center")
        let pickedStaged = receivedDrops[1].urls[0]
        let batchFolder = pickedStaged.deletingLastPathComponent()

        // Child dialog routes transfers and cancellation back to its own `onCancelTransfer` while displaying on parent.
        guard let child = surface.children.first else { throw Failure(message: "missing demo child dialog") }
        var cancelledIDs: [UInt32] = []
        child.onCancelTransfer = { cancelledIDs.append($0) }
        let dialogUpdate = FileTransferUpdate(
            transferID: 77, direction: .sending,
            purpose: .drop(streamID: child.streamID, position: NormalizedPoint(x: 0.5, y: 0.5)),
            name: "DialogFile.txt", itemCount: 1, totalBytes: 100, doneBytes: 20, phase: .transferring
        )
        child.showTransfer(dialogUpdate)
        try check(surface.transferList.entries.count == 1, "dialog transfer must appear on parent TransferList")
        surface.transferList.entries.first?.cancel()
        try check(cancelledIDs == [77], "cancel must invoke child dialog's handler")

        // Completing or cancelling a child dialog drop cleans only that batch while other batches stay intact.
        let dropBatch = drop.urls[0].deletingLastPathComponent()
        try check(FileManager.default.fileExists(atPath: batchFolder.path), "picked batch must still exist")
        try check(FileManager.default.fileExists(atPath: dropBatch.path), "drop batch must still exist")

        child.showTransfer(FileTransferUpdate(
            transferID: 77, direction: .sending,
            purpose: .drop(streamID: child.streamID, position: NormalizedPoint(x: 0.5, y: 0.5)),
            name: "DialogFile.txt", itemCount: 1, totalBytes: 100, doneBytes: 100, phase: .finished(.dropped)
        ))
        child.finishFileDrop(drop.urls)
        try check(!FileManager.default.fileExists(atPath: dropBatch.path), "finished batch must be removed immediately")
        try check(FileManager.default.fileExists(atPath: batchFolder.path), "second batch must remain while active")

        surface.finishFileDrop(receivedDrops[1].urls)
        try check(!FileManager.default.fileExists(atPath: batchFolder.path), "second batch must be removed on completion")

        // 5. Partial failure among concurrent dropped items still stages readable items and surfaces a failure badge.
        let readableTmp = workRoot.appending(path: "readable-partial.txt")
        try Data("partial".utf8).write(to: readableTmp)
        let failingProvider = NSItemProvider()
        failingProvider.suggestedName = "Missing.txt"
        failingProvider.registerFileRepresentation(forTypeIdentifier: UTType.plainText.identifier, fileOptions: [], visibility: .all) { completion in
            completion(nil, false, CocoaError(.fileNoSuchFile))
            return nil
        }
        let partialDrop = ProbeDropSession(
            items: [
                UIDragItem(itemProvider: NSItemProvider(contentsOf: readableTmp)!),
                UIDragItem(itemProvider: failingProvider),
            ],
            location: videoCenter
        )
        surface.canvas.dropInteraction(interaction, performDrop: partialDrop)
        try await wait { receivedDrops.count == 3 }
        try check(receivedDrops[2].urls.count == 1 && receivedDrops[2].urls[0].lastPathComponent == "readable-partial.txt",
                  "readable item must still stage during partial drop")
        try check(surface.transferList.entries.contains {
            if case .failed = $0.update.phase { return $0.update.itemCount == 1 }
            return false
        }, "partial failure must be shown in TransferList")
        surface.finishFileDrop(receivedDrops[2].urls)
        try check(!FileManager.default.fileExists(atPath: receivedDrops[2].urls[0].deletingLastPathComponent().path),
                  "partial drop batch must clean up on finish")
    }
}

private final class ProbeDropSession: NSObject, UIDropSession {
    let items: [UIDragItem]
    let localDragSession: (any UIDragSession)? = nil
    var progressIndicatorStyle: UIDropSessionProgressIndicatorStyle = .default
    let allowsMoveOperation = false
    let isRestrictedToDraggingApplication = false
    let progress = Progress(totalUnitCount: 1)
    private let point: CGPoint

    init(items: [UIDragItem], location: CGPoint) {
        self.items = items
        self.point = location
    }

    func location(in view: UIView) -> CGPoint { point }
    func hasItemsConforming(toTypeIdentifiers typeIdentifiers: [String]) -> Bool { false }
    func canLoadObjects(ofClass aClass: any NSItemProviderReading.Type) -> Bool { false }
    func loadObjects(ofClass aClass: any NSItemProviderReading.Type, completion: @escaping ([any NSItemProviderReading]) -> Void) -> Progress {
        completion([])
        return progress
    }
}
#endif
