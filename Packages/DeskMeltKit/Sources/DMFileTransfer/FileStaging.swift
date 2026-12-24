import Foundation

/// Where received files wait until they are dropped or saved, and moving them to their final folder.
public enum FileStaging {
    /// A new, empty folder `<root>/<name>` (created with its parents).
    public static func makeDirectory(in root: URL, name: String, fileManager: FileManager = .default) throws -> URL {
        let directory = root.appending(path: name, directoryHint: .isDirectory)
        try fileManager.createDirectory(at: directory, withIntermediateDirectories: true)
        return directory
    }

    /// Removes folders in `root` that were last changed more than `age` seconds ago (left behind by a crash).
    public static func removeStale(in root: URL, olderThan age: TimeInterval = 24 * 3600, fileManager: FileManager = .default) {
        let cutoff = Date().addingTimeInterval(-age)
        let entries = (try? fileManager.contentsOfDirectory(at: root, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        for entry in entries {
            let changed = (try? entry.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate
            if let changed, changed < cutoff { try? fileManager.removeItem(at: entry) }
        }
    }

    /// Moves `urls` into `folder`, giving each a name that is free there (`name 2`, as Finder does). Returns the new URLs.
    public static func move(_ urls: [URL], into folder: URL, fileManager: FileManager = .default) throws -> [URL] {
        try fileManager.createDirectory(at: folder, withIntermediateDirectories: true)
        return try urls.map { url in
            let destination = freeURL(for: url.lastPathComponent, in: folder, fileManager: fileManager)
            try fileManager.moveItem(at: url, to: destination)
            return destination
        }
    }

    static func freeURL(for name: String, in folder: URL, fileManager: FileManager) -> URL {
        var candidate = folder.appending(path: name)
        var number = 2
        let ext = (name as NSString).pathExtension
        let stem = ext.isEmpty ? name : String(name.dropLast(ext.count + 1))
        while fileManager.fileExists(atPath: candidate.path) || (try? candidate.checkResourceIsReachable()) == true
                || (try? fileManager.destinationOfSymbolicLink(atPath: candidate.path)) != nil {
            candidate = folder.appending(path: ext.isEmpty ? "\(stem) \(number)" : "\(stem) \(number).\(ext)")
            number += 1
        }
        return candidate
    }
}
