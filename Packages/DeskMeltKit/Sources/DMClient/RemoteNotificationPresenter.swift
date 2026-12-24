import DMLocalization
import DMProtocol
import Foundation
import os
@preconcurrency import UserNotifications
import UniformTypeIdentifiers

/// Shows notifications that appeared on a server as local ones, and turns a click on one into
/// `ConnectionManager.openNotification`. The apps install it as the notification center's delegate at launch.
@MainActor
public final class RemoteNotificationPresenter: NSObject {
    public static let shared = RemoteNotificationPresenter()

    nonisolated private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "notifications")

    /// Where clicks go.
    public weak var manager: ConnectionManager?
    /// Requests that wait for the OS's answer to the permission question (shown the first time).
    private var pendingRequests: [UNNotificationRequest] = []
    private var isCheckingAuthorization = false

    /// Installs `self` as the delegate, so that clicks and notifications shown while the app is active are handled.
    public func install(manager: ConnectionManager) {
        self.manager = manager
        UNUserNotificationCenter.current().delegate = self
    }

    /// Posts the local copy. The notifications wait while the OS's permission is asked for (the first time) and are
    /// posted once it is given, or dropped when it is not.
    public func post(_ notification: RemoteNotification, icon: Data? = nil, hostKey: String, serverName: String) {
        let content = UNMutableNotificationContent()
        content.title = notification.title.isEmpty ? notification.appName : notification.title
        content.subtitle = Self.subtitle(for: notification, serverName: serverName)
        content.body = notification.body
        content.sound = .default
        content.threadIdentifier = "\(hostKey)|\(notification.appID ?? notification.appName)"
        var userInfo: [String: Any] = [Key.hostKey: hostKey, Key.id: Int(notification.id)]
        if let appID = notification.appID { userInfo[Key.appID] = appID }
        content.userInfo = userInfo
        if let icon, let attachment = Self.iconAttachment(icon) { content.attachments = [attachment] }
        pendingRequests.append(UNNotificationRequest(identifier: "\(hostKey)#\(notification.id)", content: content, trigger: nil))
        guard !isCheckingAuthorization else { return }
        isCheckingAuthorization = true
        Task { @MainActor in
            let isAllowed = await Self.isAuthorized()
            isCheckingAuthorization = false
            let requests = pendingRequests
            pendingRequests = []
            guard isAllowed else {
                Self.logger.notice("notifications are not allowed; dropped \(requests.count) of them")
                return
            }
            for request in requests {
                do { try await UNUserNotificationCenter.current().add(request) }
                catch { Self.logger.error("could not post: \(error.localizedDescription, privacy: .public)") }
            }
        }
    }

    /// The app's icon as the image beside the notification. The system moves the file into its own store, so each
    /// notification gets a file of its own.
    private static func iconAttachment(_ png: Data) -> UNNotificationAttachment? {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("DeskMeltNotificationIcons", isDirectory: true)
        let url = folder.appendingPathComponent("\(UUID().uuidString).png")
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try png.write(to: url)
            return try UNNotificationAttachment(identifier: "icon", url: url,
                                                options: [UNNotificationAttachmentOptionsTypeHintKey: UTType.png.identifier])
        } catch {
            logger.error("could not attach the icon: \(error.localizedDescription, privacy: .public)")
            try? FileManager.default.removeItem(at: url)
            return nil
        }
    }

    /// Whether notifications may be shown; asks the first time (the answer to a refusal is only read afterwards).
    nonisolated private static func isAuthorized() async -> Bool {
        let center = UNUserNotificationCenter.current()
        switch await center.notificationSettings().authorizationStatus {
        case .authorized, .provisional:
            return true
        case .notDetermined:
            do { return try await center.requestAuthorization(options: [.alert, .sound]) }
            catch {
                logger.error("authorization failed: \(error.localizedDescription, privacy: .public)")
                return false
            }
        default:
            return false
        }
    }

    /// The app's name beside the server's, unless the title already is the app's name.
    static func subtitle(for notification: RemoteNotification, serverName: String) -> String {
        if notification.title.isEmpty { return serverName }
        let appName = notification.appName
        return L10n.text("\(appName) — \(serverName)")
    }

    enum Key {
        static let hostKey = "hostKey"
        static let id = "notificationID"
        static let appID = "appID"
    }
}

extension RemoteNotificationPresenter: UNUserNotificationCenterDelegate {
    // The notification center calls these on its own queue.
    nonisolated public func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                                   withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        completionHandler([.banner, .list, .sound])
    }

    nonisolated public func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                                   withCompletionHandler completionHandler: @escaping () -> Void) {
        let userInfo = response.notification.request.content.userInfo
        let isDefaultAction = response.actionIdentifier == UNNotificationDefaultActionIdentifier
        let hostKey = userInfo[Key.hostKey] as? String
        let id = (userInfo[Key.id] as? Int).flatMap { UInt32(exactly: $0) }
        let appID = userInfo[Key.appID] as? String
        completionHandler()
        guard isDefaultAction, let hostKey, let id else { return }
        Task { @MainActor in
            self.manager?.openNotification(hostKey: hostKey, id: id, appID: appID)
        }
    }
}
