import Foundation

// parity: P-own-app
/// Whether an app ID belongs to DeskMelt itself: a Mac bundle ID or a Windows AUMID (`com.dmng.deskmelt.*`,
/// `DeskMelt.Client`), or the executable path an unpackaged Windows app is known by (`deskmelt.exe`,
/// `deskmelt-server.exe`, `deskmelt-mcp.exe`, or legacy `deskmelt-client.exe`). Such windows
/// are never offered and such notifications never forwarded or shown: a client on the same computer as a server would
/// capture itself, or the two would pass a notification back and forth for ever. The Windows server and the Rust
/// clients use `dm_core::notification::is_own_app`; both pass `Tests/Fixtures/server/own-app.json`.
public enum OwnApp {
    public static func isOwn(appID: String) -> Bool {
        // As Rust's `trim` and `rsplit`: line breaks count as whitespace, and a path ending in a separator names no file.
        let id = appID.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if id.hasPrefix("deskmelt.") || id.hasPrefix("com.dmng.deskmelt.") { return true }
        let file = id.split(omittingEmptySubsequences: false, whereSeparator: { $0 == "\\" || $0 == "/" }).last.map(String.init) ?? id
        return file == "deskmelt.exe" || (file.hasPrefix("deskmelt-") && file.hasSuffix(".exe"))
    }
}
