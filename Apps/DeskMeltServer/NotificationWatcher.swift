import AppKit
@preconcurrency import ApplicationServices
import DMProtocol
import Foundation
import os

/// Reads the notification banners that Notification Center shows and sends them to clients (protocol 18).
///
/// Banners are Accessibility elements of `com.apple.notificationcenterui` (subrole `AXNotificationCenterBanner`, checked
/// on macOS 27 in spike S19) for the few seconds they stay on screen. A press on the banner opens the app that sent it,
/// so a click on the client's copy presses the banner while it is still there and otherwise brings the app forward.
@MainActor
final class NotificationWatcher {
    static let shared = NotificationWatcher()

    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "notifications")
    private static let centerBundleID = "com.apple.notificationcenterui"
    private static let bannerSubroles: Set<String> = ["AXNotificationCenterBanner", "AXNotificationCenterAlert"]
    private static let pollInterval: TimeInterval = 0.5
    private static let maxEntries = 100
    private static let entryLifetime: TimeInterval = 600
    private static let maxDepth = 8
    private static let observedEvents = [kAXWindowCreatedNotification, kAXCreatedNotification, kAXLayoutChangedNotification]

    private struct Entry {
        let element: AXUIElement
        let appName: String
        let appID: String?
        let date: Date
    }

    private var entries: [UInt32: Entry] = [:]
    /// Starts from the time so that a restarted server does not reuse the numbers a client still holds.
    private var nextID = UInt32(truncatingIfNeeded: Int(Date().timeIntervalSince1970))
    /// Banners already sent (or on screen when watching began), by identifier.
    private var seen: Set<String> = []
    private var isPrimed = false
    private var timer: Timer?
    private var observer: AXObserver?
    private var observedPID: pid_t?
    private var isWanted: @MainActor () -> Bool = { false }
    private var send: @MainActor (RemoteNotification) -> Void = { _ in }
    /// The installed apps by name, for a banner whose app is neither running nor in the Dock.
    private let installedApps = InstalledAppIndex()

    /// `isWanted` says whether any client wants notifications; nothing is read from Notification Center otherwise.
    func start(isWanted: @escaping @MainActor () -> Bool, send: @escaping @MainActor (RemoteNotification) -> Void) {
        self.isWanted = isWanted
        self.send = send
        installedApps.warmUp()
        timer = Timer.scheduledTimer(withTimeInterval: Self.pollInterval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
    }

    // MARK: Watching

    private func tick() {
        guard isWanted(), AXWindowController.isTrusted else {
            if observer != nil || isPrimed { stopWatching() }
            return
        }
        guard let center = NSRunningApplication.runningApplications(withBundleIdentifier: Self.centerBundleID).first else {
            stopWatching()
            return
        }
        if observedPID != center.processIdentifier { observe(center.processIdentifier) }
        scan(AXUIElementCreateApplication(center.processIdentifier))
    }

    private func stopWatching() {
        if let observer { CFRunLoopRemoveSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .defaultMode) }
        observer = nil
        observedPID = nil
        isPrimed = false
        seen = []
    }

    /// The events only make a banner show up sooner than the next poll.
    private func observe(_ processID: pid_t) {
        stopWatching()
        observedPID = processID
        var created: AXObserver?
        let callback: AXObserverCallback = { _, _, _, refcon in
            guard let refcon else { return }
            let watcher = Unmanaged<NotificationWatcher>.fromOpaque(refcon).takeUnretainedValue()
            MainActor.assumeIsolated { watcher.eventArrived() }
        }
        guard AXObserverCreate(processID, callback, &created) == .success, let created else { return }
        let app = AXUIElementCreateApplication(processID)
        let refcon = Unmanaged.passUnretained(self).toOpaque()
        for event in Self.observedEvents { AXObserverAddNotification(created, app, event as CFString, refcon) }
        CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(created), .defaultMode)
        observer = created
    }

    private func eventArrived() {
        guard isPrimed, let observedPID else { return }
        scan(AXUIElementCreateApplication(observedPID))
    }

    // MARK: Reading

    private func scan(_ center: AXUIElement) {
        AXUIElementSetMessagingTimeout(center, 0.5)
        var banners: [AXUIElement] = []
        for window in Self.value(center, kAXWindowsAttribute, as: [AXUIElement].self) ?? [] {
            Self.collectBanners(in: window, depth: 0, into: &banners)
        }
        var current: Set<String> = []
        for banner in banners {
            let description = Self.value(banner, kAXDescriptionAttribute, as: String.self)
            guard let identifier = Self.value(banner, kAXIdentifierAttribute, as: String.self) ?? description else { continue }
            current.insert(identifier)
            guard seen.insert(identifier).inserted, isPrimed else { continue }
            publish(banner, description: description)
        }
        seen.formIntersection(current)
        isPrimed = true
    }

    private static func collectBanners(in element: AXUIElement, depth: Int, into banners: inout [AXUIElement]) {
        if let subrole = value(element, kAXSubroleAttribute, as: String.self), bannerSubroles.contains(subrole) {
            banners.append(element)
            return
        }
        guard depth < maxDepth else { return }
        for child in value(element, kAXChildrenAttribute, as: [AXUIElement].self) ?? [] {
            collectBanners(in: child, depth: depth + 1, into: &banners)
        }
    }

    /// The static texts under a banner by identifier (`title`, `subtitle`, `body`).
    private static func texts(in banner: AXUIElement, depth: Int = 0) -> [String: String] {
        var texts: [String: String] = [:]
        for child in value(banner, kAXChildrenAttribute, as: [AXUIElement].self) ?? [] {
            if let identifier = value(child, kAXIdentifierAttribute, as: String.self),
               let text = value(child, kAXValueAttribute, as: String.self) {
                texts[identifier] = text
            } else if depth < 2 {
                texts.merge(Self.texts(in: child, depth: depth + 1)) { current, _ in current }
            }
        }
        return texts
    }

    private func publish(_ banner: AXUIElement, description: String?) {
        let text = NotificationBannerText(description: description, texts: Self.texts(in: banner))
        guard !(text.title.isEmpty && text.body.isEmpty) else { return }
        // The iPhone mirroring shows a DeskMelt notification (a copy of another server's) as "DeskMelt"; the bundle
        // lookup below finds it only while the Mac client runs, so the name decides first (otherwise it would loop).
        if text.isFromOwnApp { return }
        let appID = bundleID(forAppNamed: text.appName)
        if let appID, OwnApp.isOwn(appID: appID) { return }
        nextID &+= 1
        let id = nextID
        entries[id] = Entry(element: banner, appName: text.appName, appID: appID, date: Date())
        prune()
        Self.logger.info("notification \(id) from \(text.appName, privacy: .public) (\(appID ?? "unknown app", privacy: .public))")
        send(RemoteNotification(id: id, appID: appID, appName: text.appName, title: text.title, body: text.body))
    }

    private func prune() {
        let limit = Date().addingTimeInterval(-Self.entryLifetime)
        entries = entries.filter { $0.value.date > limit }
        if entries.count > Self.maxEntries {
            for (id, _) in entries.sorted(by: { $0.value.date < $1.value.date }).prefix(entries.count - Self.maxEntries) {
                entries[id] = nil
            }
        }
    }

    /// Banners name the app, not its bundle: look among the apps that are running, then those the server offers, then
    /// those installed (the identifier only: `AppLauncher.launch` still launches only what `DockApps` offers).
    private func bundleID(forAppNamed name: String) -> String? {
        guard !name.isEmpty else { return nil }
        let running = NSWorkspace.shared.runningApplications.first { $0.localizedName == name && $0.bundleIdentifier != nil }
        if let id = running?.bundleIdentifier { return id }
        if let id = DockApps.list().first(where: { $0.name == name })?.bundleID { return id }
        return installedApps.bundleID(forAppNamed: name)
    }

    // MARK: Opening

    /// Presses the banner `id` when it is still on screen, else brings the app forward, and returns the app's front
    /// window (nil when it has none to show, or while the screen is locked).
    func open(id: UInt32, appID: String?) async -> UInt32? {
        guard SessionMonitor.current(includesSystemDialog: false).acceptsInput else { return nil }
        let entry = entries[id]
        let appID = entry?.appID ?? appID
        let frontBefore = NSWorkspace.shared.frontmostApplication?.processIdentifier
        let windowsBefore = appID.flatMap(Self.processID(of:)).map { AppLauncher.windowIDs(processID: $0) } ?? []
        if let entry, AXUIElementPerformAction(entry.element, kAXPressAction as CFString) == .success {
            entries[id] = nil
            return await frontWindowAfterPress(appID: appID, frontBefore: frontBefore, windowsBefore: windowsBefore)
        }
        guard let appID else { return nil }
        return try? await AppLauncher.launch(bundleID: appID)
    }

    /// How long the windows an app had before the press are waited out, in case the press makes it open another.
    private static let openingGrace: Duration = .milliseconds(1500)

    /// The press activates the app, launching it if need be; wait for the window it opens: a new one, or another one
    /// in front. A window that was there already only answers after `openingGrace`, since the press does not say when
    /// the app has finished (an `AXPress` returns at once).
    private func frontWindowAfterPress(appID: String?, frontBefore: pid_t?, windowsBefore: [UInt32]) async -> UInt32? {
        let start = ContinuousClock.now
        let ownPID = ProcessInfo.processInfo.processIdentifier
        while start.duration(to: .now) < .seconds(6) {
            let processID: pid_t? = if let appID {
                Self.processID(of: appID)
            } else if let front = NSWorkspace.shared.frontmostApplication?.processIdentifier, front != frontBefore, front != ownPID {
                front
            } else {
                nil
            }
            if let processID {
                let now = AppLauncher.windowIDs(processID: processID)
                let changed = now.filter { !windowsBefore.contains($0) } + (now.first.map { $0 != windowsBefore.first ? [$0] : [] } ?? [])
                for id in changed where (try? await WindowCatalog.window(id)) != nil { return id }
                if !windowsBefore.isEmpty, start.duration(to: .now) > Self.openingGrace {
                    return await AppLauncher.frontWindow(processID: processID)
                }
            }
            try? await Task.sleep(for: .milliseconds(150))
        }
        return nil
    }

    private static func processID(of bundleID: String) -> pid_t? {
        NSRunningApplication.runningApplications(withBundleIdentifier: bundleID).first?.processIdentifier
    }

    private static func value<T>(_ element: AXUIElement, _ attribute: String, as type: T.Type) -> T? {
        var value: AnyObject?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success else { return nil }
        return value as? T
    }
}
