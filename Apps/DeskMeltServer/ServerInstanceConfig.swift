import DMProtocol
import DMTransport
import Foundation

/// Identity and port of this server process.
/// `--instance NAME --port N` starts an additional server on the same Mac for multi-host testing;
/// each instance keeps its own serverID and settings in a separate defaults suite.
struct ServerInstanceConfig: Sendable {
    let instanceName: String?
    let port: UInt16
    let serverID: UUID
    /// The port was given with `--port`, so the Port setting does not apply to this process.
    var isPortOverridden = false

    /// Only the default server looks for updates: a test instance runs from the same app, which the default one updates.
    var updatesItself: Bool { instanceName == nil }

    /// Settings of this instance: the standard defaults, or a suite per test instance.
    var defaults: UserDefaults {
        instanceName.flatMap { UserDefaults(suiteName: "com.dmng.deskmelt.DeskMeltServer.\($0)") } ?? .standard
    }

    /// Kept in the keychain (one per instance) so other processes cannot read it without a prompt.
    let pairingCodeService = "com.dmng.deskmelt.DeskMeltServer.pairingCode"
    var pairingCodeAccount: String { instanceName ?? "default" }

    static func fromCommandLine(_ arguments: [String] = CommandLine.arguments) -> ServerInstanceConfig {
        func value(after flag: String) -> String? {
            guard let index = arguments.firstIndex(of: flag), arguments.indices.contains(index + 1) else { return nil }
            return arguments[index + 1]
        }
        let instanceName = value(after: "--instance")
        let defaults = instanceName.flatMap { UserDefaults(suiteName: "com.dmng.deskmelt.DeskMeltServer.\($0)") } ?? .standard
        // `--port` first, then the port chosen in the settings.
        let portArgument = value(after: "--port").flatMap(UInt16.init)
        let port = portArgument
            ?? (defaults.object(forKey: "port") as? Int).flatMap(UInt16.init(exactly:))
            ?? TransportDefaults.serverPort
        let serverID: UUID
        if let stored = defaults.string(forKey: "serverID").flatMap(UUID.init(uuidString:)) {
            serverID = stored
        } else {
            serverID = UUID()
            defaults.set(serverID.uuidString, forKey: "serverID")
        }
        return ServerInstanceConfig(instanceName: instanceName, port: port, serverID: serverID, isPortOverridden: portArgument != nil)
    }
}

extension EncodingProfile {
    /// Defaults from the Phase 0 measurements (docs/development-plan.md §13): Apple silicon encodes HEVC
    /// in low-latency mode at Retina size; Intel Macs only keep up with H.264 low-latency at 1x.
    static var recommendedForThisMac: EncodingProfile {
        #if arch(arm64)
        EncodingProfile(codec: .hevc, lowLatency: true, scale: .native, maxFrameRate: 60)
        #else
        EncodingProfile(codec: .h264, lowLatency: true, scale: .oneX, maxFrameRate: 60)
        #endif
    }
}
