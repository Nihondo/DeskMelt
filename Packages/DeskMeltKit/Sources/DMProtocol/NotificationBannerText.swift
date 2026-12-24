import Foundation

/// The text of a notification banner as macOS shows it to Accessibility: a description reading "App, title, subtitle,
/// body" (with the language's comma) and static text children whose identifiers are `title`, `subtitle` and `body`.
/// Only the app's name is not in a child, so it is cut from the description.
public struct NotificationBannerText: Sendable, Equatable {
    public var appName: String
    public var title: String
    /// The subtitle and the body, on separate lines.
    public var body: String

    private static let separators = ["、", ", ", "，", "，"]

    /// The display names of DeskMelt's own apps (`CFBundleDisplayName`). A banner the iPhone mirroring puts on a Mac
    /// for a notification the iPhone client posted is named like this; `bundleID(forAppNamed:)` finds a bundle only
    /// while the Mac client runs, so the server also recognizes these by name and does not forward them again.
    public static let ownAppNames: Set<String> = ["DeskMelt", "DeskMelt Server", "DeskMelt Proxy"]

    /// Whether the banner comes from one of DeskMelt's own apps.
    public var isFromOwnApp: Bool {
        Self.ownAppNames.contains { $0.caseInsensitiveCompare(appName) == .orderedSame }
    }

    public init(description: String?, texts: [String: String]) {
        let description = description ?? ""
        let title = texts["title"] ?? ""
        let subtitle = texts["subtitle"] ?? ""
        let line = texts["body"] ?? ""
        let known = [title, subtitle, line].filter { !$0.isEmpty }
        if known.isEmpty {
            // A layout without the children: everything after the app's name is the title.
            let (name, rest) = Self.split(description)
            appName = name
            self.title = rest
            body = ""
            return
        }
        self.title = title
        body = [subtitle, line].filter { !$0.isEmpty }.joined(separator: "\n")
        appName = Self.appName(in: description, before: known)
    }

    /// The description up to the earliest of the texts, which each follow a separator.
    private static func appName(in description: String, before texts: [String]) -> String {
        var earliest: String.Index?
        for text in texts {
            for separator in separators {
                guard let range = description.range(of: separator + text) else { continue }
                if earliest == nil || range.lowerBound < earliest! { earliest = range.lowerBound }
            }
        }
        if let earliest { return String(description[..<earliest]) }
        return split(description).name
    }

    private static func split(_ description: String) -> (name: String, rest: String) {
        var first: Range<String.Index>?
        for separator in separators {
            guard let range = description.range(of: separator) else { continue }
            if first == nil || range.lowerBound < first!.lowerBound { first = range }
        }
        guard let first else { return (description, "") }
        return (String(description[..<first.lowerBound]), String(description[first.upperBound...]))
    }
}
