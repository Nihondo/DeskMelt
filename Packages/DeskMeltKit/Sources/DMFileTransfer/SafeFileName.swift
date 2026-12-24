import DMProtocol
import Foundation

/// Checks of the names and links a peer sends, before anything is written. The sender is another machine on the
/// tailnet; a path that climbs out of the destination folder must never be followed.
public enum SafeFileName {
    public enum Failure: Error, Equatable, Sendable {
        case emptyPath
        case unsafePath(String)
        case unsafeLink(String)
        case duplicate(String)
        case tooManyItems
        case sizeMismatch
    }

    /// The components of a relative path, or nil when it is empty, absolute, or has an empty, `.` or `..` component,
    /// a NUL or a backslash (a separator on Windows). Components are NFC normalized, as macOS would store them.
    public static func components(of path: String) -> [String]? {
        guard !path.isEmpty, !path.hasPrefix("/") else { return nil }
        let parts = path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        guard parts.count <= FileOffer.maxPathComponents else { return nil }
        for part in parts {
            if part.isEmpty || part == "." || part == ".." { return nil }
            if part.contains("\0") || part.contains("\\") { return nil }
        }
        return parts.map { $0.precomposedStringWithCanonicalMapping }
    }

    /// Whether a link at `path` pointing at `target` stays inside the transferred tree.
    public static func isSafeLink(target: String, at path: [String]) -> Bool {
        guard !target.isEmpty, !target.hasPrefix("/"), !target.contains("\0") else { return false }
        var depth = path.count - 1 // directories above the link
        guard depth >= 1 else { return false } // a top-level link has no tree to point into
        for part in target.split(separator: "/", omittingEmptySubsequences: true) {
            switch part {
            case ".": continue
            case "..":
                depth -= 1
                if depth < 1 { return false } // may not leave the first folder either, only reach siblings in it
            default: depth += 1
            }
        }
        return true
    }

    /// Follows the link at `path` the way the file system would, through the other links of the offer, and says
    /// whether it stays inside its first folder. `isSafeLink` counts `..` as plain text, which only holds while every
    /// folder on the way is a real one; a link to a link's parent (`a/l2 -> b/l1/..`, `a/b/l1 -> ..`) climbs higher.
    /// `links` maps the links' paths (lower case) to their targets. Loops and very long chains do not count as safe.
    static func staysInside(target: String, at path: [String], links: [String: String]) -> Bool {
        func steps(_ target: String) -> [String] {
            target.split(separator: "/", omittingEmptySubsequences: true).filter { $0 != "." }.map {
                String($0).precomposedStringWithCanonicalMapping
            }
        }
        var directory = Array(path.dropLast())
        var pending = Array(steps(target).reversed())
        var hops = 0
        while let step = pending.popLast() {
            if step == ".." {
                // Leaving the first folder is leaving the tree.
                guard directory.count > 1 else { return false }
                directory.removeLast()
                continue
            }
            directory.append(step)
            if let next = links[directory.joined(separator: "/").lowercased()] {
                hops += 1
                guard hops <= 40, !next.hasPrefix("/") else { return false }
                directory.removeLast()
                pending.append(contentsOf: steps(next).reversed())
            }
        }
        return true
    }

    /// Indexes of the links in `items` (with their `components`) that lead out of the tree.
    static func escapingLinks(in items: [FileItem], components: [[String]]) -> [Int] {
        var links: [String: String] = [:]
        for (index, item) in items.enumerated() {
            if case .symlink(let target) = item.kind { links[components[index].joined(separator: "/").lowercased()] = target }
        }
        guard !links.isEmpty else { return [] }
        return items.indices.filter { index in
            guard case .symlink(let target) = items[index].kind else { return false }
            return !staysInside(target: target, at: components[index], links: links)
        }
    }

    /// Validates an offer's items as a whole and returns each item's components.
    ///
    /// No item may lie below a link of the offer, so nothing is written through a link, and every link, followed through
    /// the others as the file system does, must stay inside its first folder.
    public static func validate(_ offer: FileOffer) throws -> [[String]] {
        guard offer.items.count <= FileOffer.maxItems else { throw Failure.tooManyItems }
        var seen = Set<String>()
        var result: [[String]] = []
        result.reserveCapacity(offer.items.count)
        var total: UInt64 = 0
        for item in offer.items {
            guard let parts = components(of: item.relativePath) else {
                throw item.relativePath.isEmpty ? Failure.emptyPath : Failure.unsafePath(item.relativePath)
            }
            if case .symlink(let target) = item.kind, target.isEmpty || target.hasPrefix("/") || target.contains("\0") {
                throw Failure.unsafeLink(item.relativePath)
            }
            // Folded the way a case-insensitive volume would treat them.
            guard seen.insert(parts.joined(separator: "/").lowercased()).inserted else {
                throw Failure.duplicate(item.relativePath)
            }
            if item.isFile {
                let (sum, overflow) = total.addingReportingOverflow(item.size)
                guard !overflow else { throw Failure.sizeMismatch }
                total = sum
            }
            result.append(parts)
        }
        guard total == offer.totalBytes else { throw Failure.sizeMismatch }
        var links = Set<String>()
        for (index, item) in offer.items.enumerated() {
            if case .symlink = item.kind { links.insert(result[index].joined(separator: "/").lowercased()) }
        }
        if !links.isEmpty {
            for (index, item) in offer.items.enumerated() {
                let parts = result[index]
                for length in 1..<max(parts.count, 1) where links.contains(parts[..<length].joined(separator: "/").lowercased()) {
                    throw Failure.unsafePath(item.relativePath)
                }
            }
            if let escaping = escapingLinks(in: offer.items, components: result).first {
                throw Failure.unsafeLink(offer.items[escaping].relativePath)
            }
        }
        return result
    }
}
