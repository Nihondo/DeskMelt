import DMProtocol
import Foundation

/// The files a sender offers: what `FileOffer` announces and where each file's bytes come from.
public struct FileManifest: Sendable {
    public struct Source: Sendable, Equatable {
        public var itemIndex: Int
        public var url: URL
    }

    public var items: [FileItem]
    /// The regular files that have data, in item order.
    public var sources: [Source]
    public var totalBytes: UInt64

    public enum Failure: Error, Equatable, Sendable {
        case nothingToSend
        case tooManyItems
        case unreadable(String)
    }

    /// Lists `urls` and everything below the directories among them. Folders (and packages such as `.app`) go before
    /// their contents; links that would leave the tree and items that cannot be read are skipped. Two dragged items
    /// with the same name get distinct names, as Finder would give them.
    public static func build(urls: [URL], fileManager: FileManager = .default) throws -> FileManifest {
        var manifest = FileManifest(items: [], sources: [], totalBytes: 0)
        var topLevelNames = Set<String>()
        for url in urls where url.isFileURL {
            let name = uniqueName(url.lastPathComponent, taken: &topLevelNames)
            try manifest.add(url, as: [name], fileManager: fileManager)
        }
        manifest.dropEscapingLinks()
        guard !manifest.items.isEmpty else { throw Failure.nothingToSend }
        return manifest
    }

    private mutating func add(_ url: URL, as path: [String], fileManager: FileManager) throws {
        guard items.count < FileOffer.maxItems else { throw Failure.tooManyItems }
        guard path.count <= FileOffer.maxPathComponents else { return }
        let keys: Set<URLResourceKey> = [.isDirectoryKey, .isSymbolicLinkKey, .fileSizeKey, .contentModificationDateKey]
        guard let values = try? url.resourceValues(forKeys: keys) else {
            if path.count == 1 { throw Failure.unreadable(url.lastPathComponent) }
            return
        }
        let modifiedAt = values.contentModificationDate.map { Int64($0.timeIntervalSince1970) }
        let relativePath = path.joined(separator: "/")
        let attributes = try? fileManager.attributesOfItem(atPath: url.path)
        let mode = (attributes?[.posixPermissions] as? NSNumber)?.intValue ?? 0

        if values.isSymbolicLink == true {
            // Links that lead out of the tree are dropped afterwards (`dropEscapingLinks`), once all links are known.
            if let target = try? fileManager.destinationOfSymbolicLink(atPath: url.path), !target.hasPrefix("/") {
                items.append(FileItem(relativePath: relativePath, kind: .symlink(target: target), modifiedAt: modifiedAt))
            }
        } else if values.isDirectory == true {
            items.append(FileItem(relativePath: relativePath, kind: .directory, modifiedAt: modifiedAt))
            let children = (try? fileManager.contentsOfDirectory(atPath: url.path)) ?? []
            for child in children.sorted() where child != ".DS_Store" {
                try add(url.appending(path: child), as: path + [child], fileManager: fileManager)
            }
        } else {
            let size = UInt64(max(values.fileSize ?? 0, 0))
            if size > 0 { sources.append(Source(itemIndex: items.count, url: url)) } // empty files need no data
            items.append(FileItem(relativePath: relativePath, kind: .file, size: size, modifiedAt: modifiedAt,
                                  isExecutable: mode & 0o111 != 0))
            totalBytes += size
        }
    }

    /// Removes the links that would lead out of the offered tree when followed through the others (absolute links, and
    /// links to places above the dragged folder, are not sent). Links have no children, so no source or index moves.
    private mutating func dropEscapingLinks() {
        let components = items.map { SafeFileName.components(of: $0.relativePath) ?? [] }
        let escaping = Set(SafeFileName.escapingLinks(in: items, components: components))
        guard !escaping.isEmpty else { return }
        var kept: [FileItem] = []
        var newIndex: [Int: Int] = [:]
        for (index, item) in items.enumerated() where !escaping.contains(index) {
            newIndex[index] = kept.count
            kept.append(item)
        }
        sources = sources.compactMap { source in newIndex[source.itemIndex].map { Source(itemIndex: $0, url: source.url) } }
        items = kept
    }

    /// `name`, or `name 2`, `name 3` … when taken (compared the way a case-insensitive volume does).
    static func uniqueName(_ name: String, taken: inout Set<String>) -> String {
        var candidate = name
        var number = 2
        while !taken.insert(candidate.precomposedStringWithCanonicalMapping.lowercased()).inserted {
            let url = URL(fileURLWithPath: name)
            let ext = url.pathExtension
            let stem = ext.isEmpty ? name : String(name.dropLast(ext.count + 1))
            candidate = ext.isEmpty ? "\(stem) \(number)" : "\(stem) \(number).\(ext)"
            number += 1
        }
        return candidate
    }
}
