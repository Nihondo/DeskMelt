import DMInput
import DMProtocol
import Foundation
import Testing
@testable import DMClient

/// The defaults of `Tests/Fixtures/settings/schema.json` (P-settings-schema): the Mac, the iPad and the iPhone here, the
/// Windows client in `dm-client-core/src/settings.rs`, Android in `dm-android/src/settings.rs`. A difference between the
/// platforms is listed with its reason; one without a reason is a bug.
@MainActor @Suite struct SettingsSchemaTests {
    private static func schema() throws -> [String: [String: Any]] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/settings/schema.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        return try #require(object?["settings"] as? [String: [String: Any]])
    }

    /// The setting under each stored name, as the stored value.
    private static func values(_ settings: ClientSettings) -> [String: Any] {
        [
            "audioMode": settings.audioMode.rawValue, "streamPriority": settings.priority.rawValue,
            "shareClipboard": settings.sharesClipboard, "transferFiles": settings.transfersFiles,
            "showRemoteNotifications": settings.showsRemoteNotifications, "showStatistics": settings.showsStatistics,
            "showDiagnostics": settings.showsDiagnostics, "statisticsStyle": settings.statisticsStyle.rawValue,
            "statisticsCorner": settings.statisticsCorner.rawValue, "windowBorder": settings.windowBorder.rawValue,
            "windowListSortOrder": settings.windowListSortOrder.rawValue, "appListSortOrder": settings.appListSortOrder.rawValue,
            "windowCardScale": settings.windowCardScale, "closeButtonAction": settings.closeButtonAction.rawValue,
            "ghostedWindowOpacity": settings.ghostedWindowOpacity, "keyboardLayout": settings.keyboardLayout.rawValue,
            "windowShortcutsSentToRemote": settings.windowShortcutsSentToRemote.map(\.rawValue).sorted(),
            "displayShortcutsSentToRemote": settings.displayShortcutsSentToRemote.map(\.rawValue).sorted(),
            "touchMode": settings.touchMode.rawValue, "trackpadEdgeScroll": settings.scrollsAtEdgesInTrackpadMode,
            "longPressDuration": settings.longPressDuration, "windowSizeMode": settings.windowSizeMode.rawValue,
            "usesLocalInputMethod": settings.usesLocalInputMethod, "windowsTitleBar": settings.windowsTitleBar.rawValue,
            "rightCommandIsWindowsKey": settings.rightCommandIsWindowsKey,
            "stageSplitShare": settings.stageSplitShare,
            "startsPictureInPictureOnLeave": settings.startsPictureInPictureOnLeave,
            "screenKeyboardLayout": settings.screenKeyboardLayout.rawValue, "screenKeyboardStyle": settings.screenKeyboardStyle.rawValue,
            "showWelcomeOnLaunch": settings.showsWelcomeOnLaunch, "seenHints": settings.seenHints,
        ]
    }

    /// Settings a device registers (`ClientSettings.registerDefaults`). The registration domain is shared by the whole
    /// process, and other tests register an iPhone's values, so these are checked through `deviceDefaults` instead.
    private static let registeredKeys: Set<String> = ["windowSizeMode", "usesLocalInputMethod"]

    private static func check(_ settings: ClientSettings, platform: String, fallback: String? = nil) throws {
        let values = Self.values(settings)
        for (key, entry) in try schema() where !registeredKeys.contains(key) {
            guard let expected = entry[platform] ?? fallback.flatMap({ entry[$0] }) ?? entry["all"] else { continue }
            let value = try #require(values[key], "\(key) is in the schema but not read here")
            #expect((value as AnyObject).isEqual(expected), "\(platform) \(key): \(value) != \(expected)")
        }
    }

    private static func freshDefaults() -> UserDefaults {
        let name = "settings-schema-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        defaults.removePersistentDomain(forName: name)
        return defaults
    }

    @Test func theMacAndTheIPadStartWithTheSchemasDefaults() throws {
        try Self.check(ClientSettings(defaults: Self.freshDefaults()), platform: "apple")
    }

    @Test func theIPhoneRegistersItsOwnDefaults() throws {
        // What `DeskMeltiOSApp` registers (`registerDeviceDefaults(isPhone:)`): a phone its own values, a Mac or an iPad
        // nothing, so that they read the fallbacks of `ClientSettings.init`.
        let schema = try Self.schema()
        let phone = ClientSettings.deviceDefaults(isPhone: true)
        #expect(ClientSettings.deviceDefaults(isPhone: false).isEmpty)
        let fallbacks: [String: Any] = ["windowSizeMode": ClientSettings.fallbackWindowSizeMode.rawValue,
                                        "usesLocalInputMethod": ClientSettings.fallbackUsesLocalInputMethod]
        for key in Self.registeredKeys {
            let entry = try #require(schema[key])
            #expect((phone[key] as AnyObject).isEqual(entry["iphone"]), "iphone \(key)")
            #expect((fallbacks[key] as AnyObject).isEqual(entry["apple"]), "apple \(key)")
        }
    }
}
