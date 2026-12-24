import Foundation
import Testing
import UniformTypeIdentifiers
@testable import DMFileTransfer

struct OutgoingFileStagingTests {
    @Test func filterAcceptsFilesMediaFoldersAndNamedTextButRejectsSnippetsAndWebLinks() {
        #expect(FileDropFilter.accepts(typeIdentifiers: [UTType.fileURL.identifier], suggestedName: nil))
        #expect(FileDropFilter.accepts(typeIdentifiers: [UTType.folder.identifier], suggestedName: "Docs"))
        #expect(FileDropFilter.accepts(typeIdentifiers: [UTType.png.identifier], suggestedName: nil))
        #expect(FileDropFilter.accepts(typeIdentifiers: [UTType.pdf.identifier], suggestedName: nil))
        #expect(FileDropFilter.accepts(typeIdentifiers: [UTType.zip.identifier], suggestedName: nil))
        #expect(FileDropFilter.accepts(typeIdentifiers: [UTType.utf8PlainText.identifier], suggestedName: "notes.txt"))

        #expect(!FileDropFilter.accepts(typeIdentifiers: [UTType.utf8PlainText.identifier], suggestedName: nil))
        #expect(!FileDropFilter.accepts(typeIdentifiers: [UTType.utf8PlainText.identifier], suggestedName: "   "))
        #expect(!FileDropFilter.accepts(typeIdentifiers: [UTType.url.identifier, UTType.utf8PlainText.identifier], suggestedName: nil))
        #expect(!FileDropFilter.accepts(typeIdentifiers: [], suggestedName: "empty.txt"))
    }

    @Test func preferredRepresentationPrefersConcreteTypesOverFileURLAndGenericItem() {
        let withFileURL = [UTType.fileURL.identifier, UTType.pdf.identifier, UTType.item.identifier]
        #expect(FileDropFilter.preferredRepresentationType(in: withFileURL) == UTType.pdf.identifier)

        let genericOnly = [UTType.fileURL.identifier, UTType.data.identifier, UTType.item.identifier]
        #expect(FileDropFilter.preferredRepresentationType(in: genericOnly) == UTType.data.identifier)

        let fileURLOnly = [UTType.fileURL.identifier]
        #expect(FileDropFilter.preferredRepresentationType(in: fileURLOnly) == UTType.item.identifier)
    }

    @Test func copyPickedItemsHandlesEmptyFilesFoldersDuplicatesAndCleansFailedBatches() throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "dm-staging-test-\(UUID().uuidString)", directoryHint: .isDirectory)
        let srcA = root.appending(path: "srcA", directoryHint: .isDirectory)
        let srcB = root.appending(path: "srcB", directoryHint: .isDirectory)
        let stagingRoot = root.appending(path: "staging", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: srcA, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: srcB, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let emptyA = srcA.appending(path: "empty.txt")
        let dupB = srcB.appending(path: "empty.txt")
        let folderA = srcA.appending(path: "Folder", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folderA, withIntermediateDirectories: true)
        let nested = folderA.appending(path: "inner.bin")

        try Data().write(to: emptyA)
        try Data("second".utf8).write(to: dupB)
        try Data([1, 2, 3]).write(to: nested)

        let batch = try OutgoingFileStaging.copyPickedItems([emptyA, dupB, folderA], in: stagingRoot)
        let (batchFolder, staged) = (batch.batchFolder, batch.stagedURLs)
        #expect(batch.failedCount == 0)
        #expect(batch.firstError == nil)
        #expect(staged.count == 3)
        #expect(staged[0].lastPathComponent == "empty.txt")
        #expect(staged[1].lastPathComponent == "empty 2.txt")
        #expect(staged[2].lastPathComponent == "Folder")
        #expect(try Data(contentsOf: staged[0]).isEmpty)
        #expect(try Data(contentsOf: staged[1]) == Data("second".utf8))
        #expect(try Data(contentsOf: staged[2].appending(path: "inner.bin")) == Data([1, 2, 3]))

        // Manifest built from staged files keeps everything isolated in `batchFolder`.
        let manifest = try FileManifest.build(urls: staged)
        #expect(manifest.items.contains { $0.relativePath == "empty.txt" && $0.size == 0 })
        #expect(manifest.items.contains { $0.relativePath == "empty 2.txt" && $0.size == 6 })
        #expect(manifest.items.contains { $0.relativePath == "Folder/inner.bin" && $0.size == 3 })
        #expect(FileManager.default.fileExists(atPath: batchFolder.path))

        // Failed batch leaves no leftover folder behind.
        let beforeCount = (try? FileManager.default.contentsOfDirectory(atPath: stagingRoot.path))?.count ?? 0
        #expect(throws: Error.self) {
            _ = try OutgoingFileStaging.copyPickedItems([root.appending(path: "missing.txt")], in: stagingRoot)
        }
        let afterCount = (try? FileManager.default.contentsOfDirectory(atPath: stagingRoot.path))?.count ?? 0
        #expect(afterCount == beforeCount)
    }

    @Test func sanitizedFilenamePreservesProviderSuggestedNameAndExtension() {
        let tempText = URL(fileURLWithPath: "/tmp/text.txt")
        #expect(OutgoingFileStaging.sanitizedFilename(from: tempText, suggestedName: "empty.txt") == "empty.txt")
        #expect(OutgoingFileStaging.sanitizedFilename(from: tempText, suggestedName: "empty") == "empty.txt")
        #expect(OutgoingFileStaging.sanitizedFilename(from: tempText, suggestedName: "notes.v2") == "notes.v2.txt")
        #expect(OutgoingFileStaging.sanitizedFilename(from: tempText, suggestedName: nil) == "text.txt")

        let tempJPEG = URL(fileURLWithPath: "/tmp/image.jpeg")
        #expect(OutgoingFileStaging.sanitizedFilename(from: tempJPEG, suggestedName: "photo.jpg") == "photo.jpg")
        #expect(OutgoingFileStaging.sanitizedFilename(from: tempJPEG, suggestedName: "IMG_0042") == "IMG_0042.jpeg")
    }

    @Test func concurrentSameNameAndDirectoryCopiesDoNotCollideOrLoseItems() async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "dm-concurrent-staging-\(UUID().uuidString)", directoryHint: .isDirectory)
        let batchFolder = try OutgoingFileStaging.makeBatchDirectory(in: root.appending(path: "batch", directoryHint: .isDirectory))
        defer { try? FileManager.default.removeItem(at: root) }

        var sourceFiles: [(url: URL, payload: Data)] = []
        for index in 0..<8 {
            let folder = root.appending(path: "src-\(index)", directoryHint: .isDirectory)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let name = index.isMultiple(of: 2) ? "same.txt" : "Same.txt"
            let url = folder.appending(path: name)
            let data = Data("payload-\(index)".utf8)
            try data.write(to: url)
            sourceFiles.append((url, data))
        }

        // Concurrent directories with identical names also allocate unique destinations cleanly.
        let dirA = root.appending(path: "parentA/SharedDir", directoryHint: .isDirectory)
        let dirB = root.appending(path: "parentB/SharedDir", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: dirA, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: dirB, withIntermediateDirectories: true)
        let dirAData = Data("dir-a".utf8)
        let dirBData = Data("dir-b".utf8)
        try dirAData.write(to: dirA.appending(path: "inside.txt"))
        try dirBData.write(to: dirB.appending(path: "inside.txt"))

        let results: [URL] = try await withThrowingTaskGroup(of: URL.self) { group in
            for (url, _) in sourceFiles {
                group.addTask { try OutgoingFileStaging.copyItem(at: url, into: batchFolder) }
            }
            group.addTask { try OutgoingFileStaging.copyItem(at: dirA, into: batchFolder) }
            group.addTask { try OutgoingFileStaging.copyItem(at: dirB, into: batchFolder) }
            var urls: [URL] = []
            for try await url in group { urls.append(url) }
            return urls
        }

        #expect(results.count == 10)
        #expect(Set(results.map { $0.lastPathComponent.lowercased() }).count == 10)
        let filePayloads = Set(sourceFiles.map(\.payload))
        let stagedFilePayloads = try Set(results.filter { $0.lastPathComponent.lowercased().hasPrefix("same") }.map { try Data(contentsOf: $0) })
        #expect(stagedFilePayloads == filePayloads)
        let stagedDirPayloads = try Set(results.filter { $0.lastPathComponent.hasPrefix("SharedDir") }.map { try Data(contentsOf: $0.appending(path: "inside.txt")) })
        #expect(stagedDirPayloads == [dirAData, dirBData])
    }

    @Test func copyPickedItemsReportsPartialFailureAlongsideStagedItems() throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "dm-partial-picked-\(UUID().uuidString)", directoryHint: .isDirectory)
        let stagingRoot = root.appending(path: "staging", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let good = root.appending(path: "good.txt")
        let missing = root.appending(path: "missing.txt")
        try Data("ok".utf8).write(to: good)

        let batch = try OutgoingFileStaging.copyPickedItems([good, missing], in: stagingRoot)
        #expect(batch.stagedURLs.count == 1)
        #expect(batch.stagedURLs[0].lastPathComponent == "good.txt")
        #expect(batch.failedCount == 1)
        #expect(batch.firstError != nil)
    }
}
