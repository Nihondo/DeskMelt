import CoreGraphics
import DMLocalization
import DMProtocol
import Foundation

/// The statistics overlay of a remote window, as labelled lines. `HostConnection` builds it from the client's and the
/// server's statistics; the platform only draws it.
public struct OverlayContent: Sendable, Equatable {
    public enum Severity: Sendable, Equatable {
        case normal
        case warning
        case critical
    }

    public struct Line: Sendable, Equatable, Identifiable {
        public var label: String
        public var text: String
        public var severity: Severity
        public var id: String { label }

        public init(label: String, text: String, severity: Severity = .normal) {
            self.label = label
            self.text = text
            self.severity = severity
        }
    }

    /// Codec, size, frame rate, bit rate, latency and round trip as the client sees them.
    public var client: Line?
    /// Captured, unchanged, skipped and sent frames per second and encoding time on the server.
    public var server: Line?
    /// Target bit rate, base round trip and queueing delay (flow control).
    public var network: Line?
    /// Dirty rectangles and capture geometry (Phase 4-3 investigation); hidden unless enabled in the settings.
    public var diagnostics: Line?
    public var audio: Line?
    public var summary: Line?
    public var isCompact: Bool

    public init(client: Line? = nil, server: Line? = nil, network: Line? = nil, diagnostics: Line? = nil, audio: Line? = nil,
                summary: Line? = nil, isCompact: Bool = false) {
        self.client = client
        self.server = server
        self.network = network
        self.diagnostics = diagnostics
        self.audio = audio
        self.summary = summary
        self.isCompact = isCompact
    }

    public var lines: [Line] {
        (isCompact ? [summary] : [client, server, network, diagnostics, audio]).compactMap { $0 }
    }

    /// Plain text, one labelled line each.
    public var text: String { lines.map { "\($0.label)  \($0.text)" }.joined(separator: "\n") }

    // MARK: Building

    // `language` is for tests (`OverlayFixtureTests` compares the English lines); the app uses the OS's language.
    // parity: P-overlay
    static func summaryLine(_ stats: StreamStats, language: String? = nil) -> Line {
        let latency = stats.latencyMilliseconds.map { String(format: "%.0f", $0) } ?? "–"
        let severity: Severity = switch stats.latencyMilliseconds ?? 0 {
        case 100...: .critical
        case 50...: .warning
        default: .normal
        }
        return Line(label: L10n.text("Summary", language: language), text: String(format: "%.0f fps  %@ ms", stats.framesPerSecond, latency), severity: severity)
    }

    static func clientLine(_ stats: StreamStats, encoding: EncodingProfile, roundTripMilliseconds: Double?, language: String? = nil) -> Line {
        let codec = "\(encoding.codec.rawValue.uppercased())\(encoding.lowLatency ? " LL" : "")"
        let latency = stats.latencyMilliseconds.map { String(format: "%.0f ms", $0) } ?? "–"
        let roundTrip = roundTripMilliseconds.map { String(format: "%.0f ms", $0) } ?? "–"
        let severity: Severity = switch stats.latencyMilliseconds ?? 0 {
        case 100...: .critical
        case 50...: .warning
        default: .normal
        }
        return Line(label: L10n.text("Client", language: language), text: L10n.format(
            "%@ %dx%d  %.0f fps  %.1f Mbps  latency %@  rtt %@", codec, stats.pixelWidth, stats.pixelHeight,
            stats.framesPerSecond, stats.megabitsPerSecond, latency, roundTrip, language: language), severity: severity)
    }

    static func serverLines(_ stats: ServerStreamStats, language: String? = nil) -> (server: Line, network: Line, diagnostics: Line) {
        let perSecond = { (count: Int) in Double(count) / max(stats.interval, 0.001) }
        let server = Line(label: L10n.text("Server", language: language), text: L10n.format(
            "@%gx  captured %.0f  unchanged %.0f  skipped %.0f  sent %.0f /s  encode %.1f ms (max %.1f)  changed %.1f%%",
            stats.scale, perSecond(stats.capturedFrames), perSecond(stats.unchangedFrames), perSecond(stats.skippedFrames),
            perSecond(stats.sentFrames), stats.averageEncodeMilliseconds, stats.maxEncodeMilliseconds, stats.changedArea * 100,
            language: language),
            severity: stats.skippedFrames > 0 ? .warning : .normal)
        let queue = stats.queueDelayMilliseconds ?? 0
        let network = Line(label: L10n.text("Network", language: language), text: L10n.format(
            "target %.1f Mbps  base rtt %@  queue %@", Double(stats.bitRate) / 1_000_000,
            stats.baseRoundTripMilliseconds.map { String(format: "%.0f ms", $0) } ?? "–",
            stats.queueDelayMilliseconds.map { String(format: "%.0f ms", $0) } ?? "–", language: language),
            severity: queue > 100 ? .critical : queue > 40 ? .warning : .normal)
        let rect = { (r: CGRect?) in r.map { String(format: "(%.0f,%.0f %.0fx%.0f)", $0.minX, $0.minY, $0.width, $0.height) } ?? "–" }
        let diagnostics = Line(label: L10n.text("Diagnostics", language: language), text:
            // The frame's size as text: a number would get digit grouping (3,116x2,798).
            L10n.text("dirty \(stats.lastDirtyCount) in \(rect(stats.lastDirtyUnion))  frame \(String(stats.pixelWidth))x\(String(stats.pixelHeight))  source \(rect(stats.sourceRect))", language: language))
        return (server, network, diagnostics)
    }

    /// `previous`: the statistics a second earlier, to flag packets dropped or run out since then. The delay is from
    /// capture on the server until the sound is heard here: the server, the network, then the queued buffer and the
    /// output device. The gaps show where packets bunch up: as sent, or only as received.
    static func audioLine(_ stats: HostAudioPlayer.Stats, previous: HostAudioPlayer.Stats?, language: String? = nil) -> Line {
        let isGrowing = previous.map { stats.droppedPackets > $0.droppedPackets || stats.underruns > $0.underruns } ?? false
        return Line(label: L10n.text("Audio", language: language), text: L10n.format(
            "%@ %.0f kbps  %@  max gap sent %.0f / arrived %.0f ms  margin %.0f ms  dropped %d  underruns %d",
            stats.codec.rawValue, stats.kilobitsPerSecond, audioDelay(stats, language: language), stats.maxSendGapMilliseconds,
            stats.maxArrivalGapMilliseconds, stats.marginMilliseconds, stats.droppedPackets, stats.underruns, language: language),
            severity: isGrowing ? .warning : .normal)
    }

    private static func audioDelay(_ stats: HostAudioPlayer.Stats, language: String?) -> String {
        guard let network = stats.networkMilliseconds else {
            return L10n.format("server %.0f ms  buffer %.0f ms  output %.0f ms", stats.serverMilliseconds,
                          stats.bufferMilliseconds, stats.outputMilliseconds, language: language)
        }
        let total = stats.serverMilliseconds + network + stats.bufferMilliseconds + stats.outputMilliseconds
        return L10n.format("delay %.0f ms (server %.0f + network %.0f + buffer %.0f + output %.0f)", total,
                      stats.serverMilliseconds, network, stats.bufferMilliseconds, stats.outputMilliseconds, language: language)
    }
}
