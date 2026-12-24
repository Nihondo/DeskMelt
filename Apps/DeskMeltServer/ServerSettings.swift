import DMProtocol
import DMTransport
import Foundation
import Observation
import Synchronization

/// The server's preferences, kept per instance (`--instance`) in the user defaults; the pairing code is in the keychain.
/// The settings window edits this object on the main actor; connection queues read `ServerSettings.current`.
@MainActor @Observable
final class ServerSettings {
    /// What client sessions need, readable from any queue.
    struct Snapshot: Sendable {
        var serverName: String
        var pairingCode: String
        var allowsOtherTailscaleUsers: Bool
        var allowsFileTransfer: Bool
        /// Notifications shown on this Mac are sent to clients that ask for them (protocol 18).
        var forwardsNotifications: Bool
        /// Where received files are kept when no app takes them; empty: the Downloads folder.
        var fileSaveFolder: String
        var encoding: EncodingProfile
    }

    enum CodecChoice: String, CaseIterable, Sendable {
        case automatic, hevc, h264
    }

    enum ResolutionChoice: String, CaseIterable, Sendable {
        case automatic, retina, oneX
    }

    private enum Key {
        static let serverName = "serverName"
        static let port = "port"
        static let keepsScreenUnlocked = "keepScreenUnlocked"
        static let allowsOtherTailscaleUsers = "allowOtherTailscaleUsers"
        static let allowsFileTransfer = "allowFileTransfer"
        static let forwardsNotifications = "forwardNotifications"
        static let fileSaveFolder = "fileSaveFolder"
        static let codec = "videoCodec"
        static let resolution = "videoResolution"
        static let frameRate = "videoFrameRate"
    }

    nonisolated static let current = Mutex(Snapshot(serverName: "", pairingCode: "", allowsOtherTailscaleUsers: false,
                                                    allowsFileTransfer: true, forwardsNotifications: true,
                                                    fileSaveFolder: "", encoding: .recommendedForThisMac))

    @ObservationIgnored private let config: ServerInstanceConfig
    @ObservationIgnored private let defaults: UserDefaults
    /// Called after any change, e.g. to keep the screen unlocked.
    @ObservationIgnored var onChange: (() -> Void)?

    /// Empty uses the Mac's name.
    var serverNameOverride: String { didSet { save(serverNameOverride, Key.serverName) } }
    /// Takes effect when the server starts; `--port` overrides it.
    var port: Int { didSet { save(port, Key.port) } }
    var keepsScreenUnlocked: Bool { didSet { save(keepsScreenUnlocked, Key.keepsScreenUnlocked) } }
    var allowsOtherTailscaleUsers: Bool { didSet { save(allowsOtherTailscaleUsers, Key.allowsOtherTailscaleUsers) } }
    /// Files dropped on the server's windows are accepted (protocol 16).
    var allowsFileTransfer: Bool { didSet { save(allowsFileTransfer, Key.allowsFileTransfer) } }
    /// Notifications that appear on this Mac are sent to clients (protocol 18); reading them needs Accessibility.
    var forwardsNotifications: Bool { didSet { save(forwardsNotifications, Key.forwardsNotifications) } }
    /// A folder path; empty uses Downloads.
    var fileSaveFolder: String { didSet { save(fileSaveFolder, Key.fileSaveFolder) } }
    var codec: CodecChoice { didSet { save(codec.rawValue, Key.codec) } }
    var resolution: ResolutionChoice { didSet { save(resolution.rawValue, Key.resolution) } }
    var maxFrameRate: Int { didSet { save(maxFrameRate, Key.frameRate) } }
    private(set) var pairingCode: String

    init(config: ServerInstanceConfig) {
        self.config = config
        defaults = config.defaults
        serverNameOverride = defaults.string(forKey: Key.serverName) ?? ""
        port = defaults.object(forKey: Key.port) as? Int ?? Int(TransportDefaults.serverPort)
        keepsScreenUnlocked = defaults.bool(forKey: Key.keepsScreenUnlocked)
        allowsOtherTailscaleUsers = defaults.bool(forKey: Key.allowsOtherTailscaleUsers)
        allowsFileTransfer = defaults.object(forKey: Key.allowsFileTransfer) as? Bool ?? true
        forwardsNotifications = defaults.object(forKey: Key.forwardsNotifications) as? Bool ?? true
        fileSaveFolder = defaults.string(forKey: Key.fileSaveFolder) ?? ""
        codec = defaults.string(forKey: Key.codec).flatMap(CodecChoice.init(rawValue:)) ?? .automatic
        resolution = defaults.string(forKey: Key.resolution).flatMap(ResolutionChoice.init(rawValue:)) ?? .automatic
        maxFrameRate = defaults.object(forKey: Key.frameRate) as? Int ?? 60
        pairingCode = KeychainStore.read(service: config.pairingCodeService, account: config.pairingCodeAccount) ?? ""
        if pairingCode.isEmpty { regeneratePairingCode() }
        publish()
    }

    /// The name clients show for this server.
    var serverName: String {
        let base = serverNameOverride.trimmingCharacters(in: .whitespaces).isEmpty ? Self.macName : serverNameOverride
        return config.instanceName.map { "\(base) (\($0))" } ?? base
    }

    static var macName: String { Host.current().localizedName ?? ProcessInfo.processInfo.hostName }

    /// The encoding new streams use when the client does not ask for one.
    var encoding: EncodingProfile {
        var profile = EncodingProfile.recommendedForThisMac
        switch codec {
        case .automatic: break
        case .hevc: profile.codec = .hevc
        case .h264: profile.codec = .h264
        }
        switch resolution {
        case .automatic: break
        case .retina: profile.scale = .native
        case .oneX: profile.scale = .oneX
        }
        profile.maxFrameRate = maxFrameRate
        return profile
    }

    /// A new code; clients that saved the old one need the new one the next time they connect.
    func regeneratePairingCode() {
        let code = PairingCode.generate()
        KeychainStore.write(code, service: config.pairingCodeService, account: config.pairingCodeAccount)
        pairingCode = code
        publish()
        // A six-digit code on show would hand out the old pairing code (G-94): its window closes.
        OneTimePairing.shown.withLock { $0 = nil }
    }

    private func save(_ value: Any, _ key: String) {
        defaults.set(value, forKey: key)
        publish()
        onChange?()
    }

    private func publish() {
        let snapshot = Snapshot(serverName: serverName, pairingCode: pairingCode,
                                allowsOtherTailscaleUsers: allowsOtherTailscaleUsers,
                                allowsFileTransfer: allowsFileTransfer, forwardsNotifications: forwardsNotifications,
                                fileSaveFolder: fileSaveFolder, encoding: encoding)
        Self.current.withLock { $0 = snapshot }
    }
}
