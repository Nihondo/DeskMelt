import Foundation
import UniformTypeIdentifiers

/// Decides which drag-and-drop item providers carry files/folders (versus plain text snippets or web URLs)
/// and picks the concrete representation type for `NSItemProvider.loadFileRepresentation`.
public enum FileDropFilter: Sendable {
    private static let genericTypes: Set<String> = [
        UTType.item.identifier,
        UTType.content.identifier,
        UTType.data.identifier,
    ]

    /// Whether an item provider with `typeIdentifiers` and `suggestedName` represents a sendable file, folder, or media item.
    public static func accepts(typeIdentifiers: [String], suggestedName: String?) -> Bool {
        let types = typeIdentifiers.compactMap { UTType($0) }
        guard !types.isEmpty else { return false }
        let hasFileName = !(suggestedName?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ?? true)
        for type in types {
            if type.conforms(to: .fileURL) || type.conforms(to: .folder) || type.conforms(to: .package)
                || type.conforms(to: .image) || type.conforms(to: .audiovisualContent)
                || type.conforms(to: .archive) || type.conforms(to: .pdf) {
                return true
            }
            if type.conforms(to: .data), !type.conforms(to: .url) {
                if !type.conforms(to: .text) || hasFileName { return true }
            }
        }
        return hasFileName && types.contains { $0.conforms(to: .item) }
    }

    /// Picks the best type identifier to pass to `NSItemProvider.loadFileRepresentation(forTypeIdentifier:)`.
    /// Concrete file/folder types come before `public.item`/`public.data` and avoid `public.file-url` / `public.url`.
    public static func preferredRepresentationType(in typeIdentifiers: [String]) -> String? {
        let nonURLTypes = typeIdentifiers.filter { identifier in
            guard let type = UTType(identifier) else { return true }
            return !type.conforms(to: .url)
        }
        if let specific = nonURLTypes.first(where: { !genericTypes.contains($0) }) { return specific }
        if let fallback = nonURLTypes.first { return fallback }
        return typeIdentifiers.contains(UTType.fileURL.identifier) ? UTType.item.identifier : typeIdentifiers.first
    }
}

/// Copies picked or dropped outgoing files (including directories and security-scoped cloud items) into an app-owned
/// staging batch folder so `FileManifest` and `FileTransferSender` can read them safely after UIKit/SwiftUI callbacks return.
public enum OutgoingFileStaging: Sendable {
    private final class ReservationRegistry: @unchecked Sendable {
        static let shared = ReservationRegistry()
        private let lock = NSLock()
        private var reservedByFolder: [String: Set<String>] = [:]

        func reserveFreeURL(for name: String, in folder: URL, fileManager: FileManager) -> URL {
            let folderKey = folder.standardizedFileURL.path
            return lock.withLock {
                var inFlight = reservedByFolder[folderKey] ?? []
                let candidate = Self.findFreeURL(for: name, in: folder, fileManager: fileManager, reserved: inFlight)
                inFlight.insert(candidate.lastPathComponent.lowercased())
                reservedByFolder[folderKey] = inFlight
                return candidate
            }
        }

        func release(_ destination: URL, in folder: URL) {
            let folderKey = folder.standardizedFileURL.path
            let nameKey = destination.lastPathComponent.lowercased()
            lock.withLock {
                guard var inFlight = reservedByFolder[folderKey] else { return }
                inFlight.remove(nameKey)
                reservedByFolder[folderKey] = inFlight.isEmpty ? nil : inFlight
            }
        }

        private static func findFreeURL(for name: String, in folder: URL, fileManager: FileManager,
                                        reserved: Set<String>) -> URL {
            var candidate = folder.appending(path: name)
            var number = 2
            let ext = (name as NSString).pathExtension
            let stem = ext.isEmpty ? name : String(name.dropLast(ext.count + 1))
            while reserved.contains(candidate.lastPathComponent.lowercased())
                || fileManager.fileExists(atPath: candidate.path)
                || (try? candidate.checkResourceIsReachable()) == true
                || (try? fileManager.destinationOfSymbolicLink(atPath: candidate.path)) != nil {
                candidate = folder.appending(path: ext.isEmpty ? "\(stem) \(number)" : "\(stem) \(number).\(ext)")
                number += 1
            }
            return candidate
        }
    }

    public static var defaultRoot: URL {
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return caches.appending(path: "DeskMelt/Outgoing", directoryHint: .isDirectory)
    }

    public static func makeBatchDirectory(in root: URL = defaultRoot, fileManager: FileManager = .default) throws -> URL {
        try FileStaging.makeDirectory(in: root, name: UUID().uuidString, fileManager: fileManager)
    }

    /// Copies a single file or directory from `sourceURL` into `batchFolder` using security-scoped access and file
    /// coordination when needed, returning the staged URL with a collision-free name.
    public static func copyItem(at sourceURL: URL, into batchFolder: URL, preferredName: String? = nil,
                                fileManager: FileManager = .default) throws -> URL {
        guard sourceURL.isFileURL else {
            throw CocoaError(.fileNoSuchFile, userInfo: [NSURLErrorKey: sourceURL])
        }
        let scoped = sourceURL.startAccessingSecurityScopedResource()
        defer { if scoped { sourceURL.stopAccessingSecurityScopedResource() } }

        let filename = sanitizedFilename(from: sourceURL, suggestedName: preferredName)
        var coordinationError: NSError?
        var copyResult: Result<URL, Error>?
        let coordinator = NSFileCoordinator(filePresenter: nil)
        coordinator.coordinate(readingItemAt: sourceURL, options: [], error: &coordinationError) { coordinatedURL in
            let destination = ReservationRegistry.shared.reserveFreeURL(for: filename, in: batchFolder, fileManager: fileManager)
            defer { ReservationRegistry.shared.release(destination, in: batchFolder) }
            copyResult = Result {
                try fileManager.copyItem(at: coordinatedURL, to: destination)
                return destination
            }
        }
        if let coordinationError { throw coordinationError }
        guard let copyResult else { throw CocoaError(.fileReadUnknown) }
        return try copyResult.get()
    }

    /// Stages all picked file/directory URLs into a newly created batch folder. Cleans up the folder if nothing succeeds,
    /// and reports partial failure counts alongside staged items when only part of a selection could be copied.
    public static func copyPickedItems(_ urls: [URL], in root: URL = defaultRoot,
                                       fileManager: FileManager = .default) throws -> (batchFolder: URL, stagedURLs: [URL], failedCount: Int, firstError: Error?) {
        let batchFolder = try makeBatchDirectory(in: root, fileManager: fileManager)
        var staged: [URL] = []
        var failedCount = 0
        var firstError: Error?
        for url in urls {
            do {
                staged.append(try copyItem(at: url, into: batchFolder, fileManager: fileManager))
            } catch {
                failedCount += 1
                if firstError == nil { firstError = error }
            }
        }
        if staged.isEmpty {
            try? fileManager.removeItem(at: batchFolder)
            throw firstError ?? CocoaError(.fileReadNoSuchFile)
        }
        return (batchFolder, staged, failedCount, firstError)
    }

    public static func sanitizedFilename(from sourceURL: URL, suggestedName: String?) -> String {
        let fallbackRaw = sourceURL.lastPathComponent
        let urlExtension = sourceURL.pathExtension
        if let rawSuggested = suggestedName?.trimmingCharacters(in: .whitespacesAndNewlines),
           !rawSuggested.isEmpty, rawSuggested != "/", rawSuggested != ".", rawSuggested != ".." {
            // Take only the trailing path component in case a provider includes directories.
            let clean = (rawSuggested as NSString).lastPathComponent
            if !clean.isEmpty, clean != "/", clean != ".", clean != ".." {
                return appendingExtensionIfNeeded(urlExtension, to: clean)
            }
        }
        if !fallbackRaw.isEmpty, fallbackRaw != "/", fallbackRaw != ".", fallbackRaw != ".." { return fallbackRaw }
        return "File"
    }

    private static func appendingExtensionIfNeeded(_ ext: String, to name: String) -> String {
        guard !ext.isEmpty else { return name }
        let nameExt = (name as NSString).pathExtension
        if nameExt.caseInsensitiveCompare(ext) == .orderedSame { return name }
        if !nameExt.isEmpty,
           let nameType = UTType(filenameExtension: nameExt),
           let extType = UTType(filenameExtension: ext),
           !nameType.isDynamic, !extType.isDynamic,
           nameType.conforms(to: extType) || extType.conforms(to: nameType) {
            return name
        }
        return "\(name).\(ext)"
    }
}
