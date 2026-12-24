import CoreGraphics
import DMProtocol
import Foundation
import Testing

/// The desktop widgets a Mac server lists (G-102): which windows are widgets, their keys, titles and content.
struct WidgetCatalogTests {
    private static let layer = -2147483601

    private static func found(_ windowID: UInt32, _ identifier: String, x: CGFloat, y: CGFloat, width: CGFloat = 180,
                              height: CGFloat = 180, title: String? = "Title", appName: String? = "App") -> WidgetCatalog.Found {
        let frame = CGRect(x: x, y: y, width: width, height: height)
        return WidgetCatalog.Found(windowID: windowID, windowFrame: frame, windowTitle: title, identifier: identifier,
                                   appName: appName, contentFrame: frame.insetBy(dx: 8, dy: 8))
    }

    @Test func onlyNotificationCentersWindowsBetweenTheDesktopIconsAndNormalWindowsAreWidgets() {
        let frame = CGRect(x: 0, y: 0, width: 180, height: 180)
        #expect(WidgetCatalog.isWidgetWindow(bundleID: "com.apple.notificationcenterui", layer: Self.layer, isOnScreen: true, frame: frame))
        #expect(!WidgetCatalog.isWidgetWindow(bundleID: "com.apple.finder", layer: Self.layer, isOnScreen: true, frame: frame))
        #expect(!WidgetCatalog.isWidgetWindow(bundleID: "com.apple.notificationcenterui", layer: 0, isOnScreen: true, frame: frame))
        #expect(!WidgetCatalog.isWidgetWindow(bundleID: "com.apple.notificationcenterui", layer: 23, isOnScreen: true, frame: frame))
        #expect(!WidgetCatalog.isWidgetWindow(bundleID: "com.apple.notificationcenterui", layer: Self.layer, isOnScreen: false, frame: frame))
        #expect(!WidgetCatalog.isWidgetWindow(bundleID: "com.apple.notificationcenterui", layer: Self.layer, isOnScreen: true,
                                              frame: CGRect(x: 0, y: 0, width: 40, height: 180)))
    }

    @Test func theAppComesFromALocalWidgetIdentifierOnly() {
        #expect(WidgetCatalog.bundleID(ofIdentifier: "widget-local:com.apple.iCal:com.apple.iCal.CalendarWidgetExtension:Month")
                == "com.apple.iCal")
        #expect(WidgetCatalog.bundleID(ofIdentifier: "widget-remote:com.example:ext:kind") == nil)
        #expect(WidgetCatalog.bundleID(ofIdentifier: "widget-local::ext") == nil)
    }

    @Test func anInternalTitleGivesWayToTheAppName() {
        #expect(WidgetCatalog.title(windowTitle: "com.apple.weather::com.apple.weather.widget", appName: "Weather") == "Weather")
        #expect(WidgetCatalog.title(windowTitle: "", appName: "Weather") == "Weather")
        #expect(WidgetCatalog.title(windowTitle: nil, appName: "Weather") == "Weather")
        #expect(WidgetCatalog.title(windowTitle: "Month", appName: "Calendar") == "Month")
    }

    @Test func keysCountWidgetsOfTheSameKindAndSizeFromTheTopThenTheLeft() {
        let clock = "widget-local:com.apple.clock:ext:World"
        let entries = WidgetCatalog.entries(from: [
            Self.found(3, clock, x: 200, y: 0),
            Self.found(1, clock, x: 0, y: 200),
            Self.found(2, clock, x: 0, y: 0),
            Self.found(4, clock, x: 400, y: 0, width: 360),
            Self.found(5, "widget-remote:com.example:ext:kind", x: 600, y: 0),
        ])
        #expect(entries.map(\.info.windowID) == [2, 3, 4, 1])
        #expect(entries.map(\.info.key) == ["\(clock)#180x180#1", "\(clock)#180x180#2", "\(clock)#360x180#1", "\(clock)#180x180#3"])
    }

    @Test func theSizeIsTheContentInsideTheTransparentMargin() throws {
        let entry = try #require(WidgetCatalog.entries(from: [
            Self.found(7, "widget-local:com.apple.Notes:ext:Folder", x: 2512, y: 398, width: 360, height: 180,
                       title: "Folder", appName: "Notes"),
        ]).first)
        #expect(entry.contentRect == CGRect(x: 8, y: 8, width: 344, height: 164))
        #expect(entry.info == WidgetInfo(windowID: 7, key: "widget-local:com.apple.Notes:ext:Folder#360x180#1", title: "Folder",
                                         appName: "Notes", bundleID: "com.apple.Notes", size: CGSize(width: 344, height: 164)))
    }

    @Test func withoutAnAppNameTheBundleIDNamesIt() throws {
        let entry = try #require(WidgetCatalog.entries(from: [
            Self.found(9, "widget-local:com.example.app:ext:kind", x: 0, y: 0, title: nil, appName: nil),
        ]).first)
        #expect(entry.info.appName == "com.example.app")
        #expect(entry.info.title == "com.example.app")
    }

    @Test func picturesAreGivenOnlyForTheCurrentList() {
        let book = WidgetBook()
        let entries = WidgetCatalog.entries(from: [Self.found(5, "widget-local:a:b:c", x: 0, y: 0)])
        let first = book.record(entries)
        let second = book.record(entries)
        #expect(second.generation == first.generation + 1)
        let stale = book.entries(for: WidgetPictureRequest(generation: first.generation, windowIDs: [5], scale: 2))
        #expect(stale.generation == second.generation)
        #expect(stale.entries.map(\.windowID) == [5])
        #expect(stale.entries.allSatisfy { $0.entry == nil })
        let current = book.entries(for: WidgetPictureRequest(generation: second.generation, windowIDs: [5, 6], scale: 2))
        #expect(current.entries.map { $0.entry != nil } == [true, false])
    }

    @Test func anEntryKeepsItsWindowSizeAndAResizedWidgetIsNotPictured() throws {
        let entry = try #require(WidgetCatalog.entries(from: [Self.found(7, "widget-local:a:b:c", x: 0, y: 0)]).first)
        #expect(WidgetCatalog.keepsListedSize(entry.windowSize, listed: entry.windowSize))
        #expect(WidgetCatalog.keepsListedSize(CGSize(width: entry.windowSize.width + 0.4, height: entry.windowSize.height),
                                              listed: entry.windowSize))
        #expect(!WidgetCatalog.keepsListedSize(CGSize(width: entry.windowSize.width * 2, height: entry.windowSize.height),
                                               listed: entry.windowSize))
    }

    @Test func aRequestOfNoListedWidgetAnswersEveryIDWithoutAPicture() async {
        let pictures = await WidgetCatalog.pictures(of: [(windowID: 5, entry: nil), (windowID: 5, entry: nil), (windowID: 6, entry: nil)],
                                                    scale: 2)
        #expect(pictures == [WidgetPicture(windowID: 5, jpeg: nil), WidgetPicture(windowID: 5, jpeg: nil),
                             WidgetPicture(windowID: 6, jpeg: nil)])
    }
}
