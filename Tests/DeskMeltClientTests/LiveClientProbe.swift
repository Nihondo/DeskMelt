import AVFoundation
import CoreVideo
import CoreImage
import Darwin
import DMClient
import DMProtocol
import DMTransport
import Foundation

/// Test-only observer of real HostConnection/native-view rendering. No clipboard, audio or file transfers.
@MainActor final class LiveClientProbe {
    static var active: LiveClientProbe?
    struct Configuration: Codable {
        let host: String
        let port: UInt16
        let controlPort: UInt16
        let pairing: String
        let controlToken: String
        let report: String
    }
    let configuration: Configuration
    var windows: [(StreamStarted, any RemoteWindowSession)] = []
    var frames: [[String: Any]] = []
    var clocks: [[String: Any]] = []
    var checks: [String] = []
    var phase = "start"
    var serialPresentation = false
    private var clock = ClockOffsetEstimator(capacity: 32)
    private let imageContext = CIContext()

    init(_ configuration: Configuration) { self.configuration = configuration }
    func register(_ started: StreamStarted, _ window: any RemoteWindowSession) { windows.append((started, window)) }

    func control(_ values: [String: Any]) throws -> [String: Any] {
        var payload = values; payload["token"] = configuration.controlToken
        let socket = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard socket >= 0 else { throw failure("control socket") }
        defer { Darwin.close(socket) }
        var timeout = timeval(tv_sec: 3, tv_usec: 0)
        setsockopt(socket, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
        var address = sockaddr_in();address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        address.sin_family = sa_family_t(AF_INET);address.sin_port = configuration.controlPort.bigEndian
        guard inet_pton(AF_INET, configuration.host, &address.sin_addr) == 1 else { throw failure("expected numeric QA gateway address") }
        let result = withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) { Darwin.connect(socket, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
        }
        guard result == 0 else { throw failure("control connect: \(errno)") }
        var data = try JSONSerialization.data(withJSONObject: payload);data.append(10)
        let sent = HostClock.now()
        let length = data.withUnsafeBytes { Darwin.send(socket, $0.baseAddress!, $0.count, 0) }
        guard length == data.count else { throw failure("control write") }
        var response = [UInt8](repeating: 0, count: 2048)
        let count = Darwin.recv(socket, &response, response.count, 0)
        let received = HostClock.now()
        guard count > 0, let value = try JSONSerialization.jsonObject(with: Data(response.prefix(count))) as? [String: Any],
              value["accepted"] as? Bool == true, let server = value["server_time"] as? UInt64 else { throw failure("control response") }
        clock.add(clientSent: sent, serverTime: server, clientReceived: received)
        clocks.append(["client_sent_ns":sent,"server_ns":server,"client_received_ns":received])
        return value
    }

    func failure(_ text: String) -> NSError { NSError(domain: "DeskMelt.CodecQA", code: 1, userInfo: [NSLocalizedDescriptionKey:text]) }
    func optional<T>(_ value: T?) -> Any { value.map { $0 as Any } ?? NSNull() }

    func wait(_ label: String, seconds: Double = 15, _ predicate: () -> Bool) async throws {
        let end = Date().addingTimeInterval(seconds)
        while !predicate() {
            if Date() > end { throw failure("timeout: \(label)") }
            try await Task.sleep(for: .milliseconds(30))
        }
    }

    func frameID(_ pixel: CVPixelBuffer) -> (UInt32, UInt32)? {
        let width = CVPixelBufferGetWidth(pixel), height = CVPixelBufferGetHeight(pixel)
        guard width > 0, height > 0, width <= 4096, height <= 4096 else { return nil }
        // Renderer buffers may use compressed IOSurface formats. Resolve through Core Image instead of
        // assuming that a successful CVPixelBufferLockBaseAddress exposes ordinary NV12/BGRA rows.
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        imageContext.render(CIImage(cvPixelBuffer: pixel), toBitmap: &bytes, rowBytes: width * 4,
                            bounds: CGRect(x: 0,y: 0,width: width,height: height), format: .RGBA8,
                            colorSpace: CGColorSpaceCreateDeviceRGB())
        func marker(_ row: Int) -> UInt32 {
            var id: UInt32 = 0
            for bit in 0..<16 {
                if bytes[row * width * 4 + (2 * bit + 1) * width / 32 * 4] > 126 { id |= 1 << bit }
            }
            return id
        }
        // Preserve both row conventions; the server paint trace resolves orientation independently.
        return (marker(height * 4 / 5), marker(height / 5))
    }

    func collect(_ sessions: [any RemoteWindowSession], seconds: Double = 3) async throws {
        if serialPresentation && sessions.count > 1 {
            for session in sessions { try await collect([session],seconds:max(1.5,seconds/Double(sessions.count))) }
            return
        }
        if serialPresentation { sessions.first?.present() }
        try await Task.sleep(for: .milliseconds(300))
        let end = Date().addingTimeInterval(seconds)
        var last: [UInt32: UInt64] = [:]
        var seen: [UInt32: Int] = [:]
        while Date() < end {
            for session in sessions where session.isOpen {
                if session.videoRenderer.status == .failed { throw failure("native renderer failed: \(String(describing: session.videoRenderer.error))") }
                if let pixel = session.videoRenderer.displayedPixelBuffer(), let ids = frameID(pixel) {
                    let signature = UInt64(ids.0) | UInt64(ids.1) << 32
                    if last[session.windowID] == signature { continue }
                    last[session.windowID] = signature;seen[session.windowID,default:0] += 1
                    frames.append(["phase":phase,"window_id":session.windowID,"stream_id":session.streamID,"id":ids.0,"alternate_id":ids.1,
                                   "pixel_format":CVPixelBufferGetPixelFormatType(pixel),
                                   "client_read_ns":HostClock.now(),"width":CVPixelBufferGetWidth(pixel),"height":CVPixelBufferGetHeight(pixel)])
                }
            }
            try await Task.sleep(for: .milliseconds(8))
        }
        for session in sessions {
            guard seen[session.windowID,default:0] >= 10 else { throw failure("too few newly displayed frames in \(phase), window \(session.windowID): \(seen)") }
        }
        checks.append(phase)
    }

    func run(manager: ConnectionManager) async -> Bool {
        let settings = manager.settings
        settings.sharesClipboard = false;settings.transfersFiles = false;settings.showsRemoteNotifications = false
        settings.audioMode = .off;settings.showsRemoteAppsInDock = false;settings.windowSizeMode = .keep
        var connection: HostConnection?
        var succeeded = false
        var reason: String?
        do {
            _ = try control(["codec":"automatic","hide_child":true,"cover_display":false,"pause":false])
            for _ in 0..<12 { _ = try control([:]);try await Task.sleep(for: .milliseconds(7)) }
            let host = manager.connect(host: configuration.host, port: configuration.port, pairingCode: configuration.pairing)
            connection = host
            try await wait("hello/window list") { host.state == .connected && host.windows.contains { $0.title == "DeskMelt HEVC QA parent" } }
            guard host.defaultEncoding?.codec == .hevc else { throw failure("automatic hello did not prefer HEVC") }
            let parentInfo = host.windows.first { $0.title == "DeskMelt HEVC QA parent" }!
            let secondInfo = host.windows.first { $0.title == "DeskMelt HEVC QA second" }!
            guard host.windows.allSatisfy({ $0.title.hasPrefix("DeskMelt HEVC QA") }) else { throw failure("fixture catalog is not isolated") }
            host.open(parentInfo)
            try await wait("parent HEVC") { windows.contains { $0.0.window.windowID == parentInfo.windowID } }
            let parent = windows.first { $0.0.window.windowID == parentInfo.windowID }!.1
            guard windows.last!.0.encoding.codec == .hevc else { throw failure("parent codec") }
            phase = "HEVC window";try await collect([parent], seconds: 5)
            _ = try control(["pause":true])
            try await Task.sleep(for: .seconds(2))
            guard parent.videoRenderer.status != .failed, parent.videoRenderer.displayedPixelBuffer() != nil else { throw failure("still/refine lost native image") }
            _ = try control(["pause":false])
            phase = "HEVC still/refine resume";try await collect([parent])
            host.open(secondInfo)
            try await wait("second HEVC") { windows.contains { $0.0.window.windowID == secondInfo.windowID } }
            let second = windows.last!.1
            guard windows.last!.0.encoding.codec == .hevc else { throw failure("second codec") }
            phase = "multiple HEVC windows";try await collect([parent,second])
            host.stopViewing(windowID: secondInfo.windowID)
            _ = try control(["codec":"h264","show_child":true])
            try await wait("child inherits HEVC") { windows.contains { $0.0.parentStreamID == parent.streamID } }
            let child = windows.last!
            guard child.0.encoding.codec == .hevc else { throw failure("child changed to global H264 preference") }
            phase = "HEVC child after H264 preference";try await collect([parent,child.1])
            _ = try control(["hide_child":true])
            host.open(secondInfo)
            try await wait("new H264 stream") { windows.filter { $0.0.window.windowID == secondInfo.windowID }.count == 2 }
            let newSecond = windows.last!
            guard newSecond.0.encoding.codec == .h264 else { throw failure("new stream did not use changed preference") }
            let priorWidth = frames.last { ($0["window_id"] as? UInt32) == parent.windowID }?["width"] as? Int
            parent.onResize?(CGSize(width: 800,height: 500))
            try await Task.sleep(for: .seconds(1))
            phase = "resized HEVC with new H264 window";try await collect([parent,newSecond.1],seconds:5)
            guard frames.last(where: { ($0["window_id"] as? UInt32) == parent.windowID })?["width"] as? Int != priorWidth else { throw failure("resize did not change decoded dimensions") }
            _ = try control(["hide_child":true,"codec":"hevc","cover_display":true])
            try await Task.sleep(for: .seconds(1))
            host.refreshWindows()
            try await wait("covered synthetic display") { host.windows.contains { $0.isDisplay } }
            let displayInfo = host.windows.first { $0.isDisplay }!
            host.open(displayInfo)
            try await wait("display HEVC") { windows.contains { $0.0.window.isDisplay } }
            let display = windows.last!
            guard display.0.encoding.codec == .hevc else { throw failure("display codec") }
            phase = "HEVC covered display";try await collect([display.1],seconds:5)
            host.stopViewing(windowID: displayInfo.windowID)
            _ = try control(["cover_display":false,"codec":"h264"])
            let parentCreations = windows.filter { $0.0.window.windowID == parentInfo.windowID }.count
            _ = try control(["disconnect":UUID().uuidString])
            // Stream IDs are scoped to a connection and may be reused. A new HelloAck/default plus fresh displayed
            // frames on the retained windows proves reattachment without assuming that their numeric IDs change.
            try await wait("reconnect/new hello",seconds:25) { host.state == .connected && host.defaultEncoding?.codec == .h264 }
            guard host.defaultEncoding?.codec == .h264 else { throw failure("reconnect did not receive latest H264 default") }
            phase = "reconnect after default changes";try await collect([parent,newSecond.1],seconds:5)
            guard windows.filter({ $0.0.window.windowID == parentInfo.windowID }).count == parentCreations else { throw failure("reconnect replaced the retained native window") }
            for _ in 0..<8 { _ = try control([:]);try await Task.sleep(for: .milliseconds(7)) }
            succeeded = true
        } catch { reason = String(describing:error) }
        if let connection { manager.remove(connection) }
        for saved in manager.servers.servers { manager.servers.forget(saved) }
        _ = try? control(["cover_display":false,"hide_child":true,"codec":"automatic","pause":false])
        let starts = windows.map { item in ["initial_stream_id":item.0.streamID,"current_stream_id":item.1.streamID,
            "window_id":item.0.window.windowID,"codec":item.0.encoding.codec.rawValue,"parent_stream_id":optional(item.0.parentStreamID),
            "title":item.0.window.title] as [String:Any] }
        let report: [String:Any] = ["success":succeeded,"error":optional(reason),"checks":checks,"starts":starts,
            "frames":frames,"clock_samples":clocks,"server_minus_client_ns":optional(clock.offset),
            "scope":"Actual WGC/network/HostConnection/native renderer. Displayed-pixel readback sampled every 8ms; paint-to-observation includes polling/readback. SSH gateway transport is recorded separately."]
        do { let data = try JSONSerialization.data(withJSONObject: report,options:[.prettyPrinted,.sortedKeys]);try data.write(to:URL(fileURLWithPath:configuration.report)) }
        catch { print("CODEC_QA_REPORT_FAILED \(error)");return false }
        print("CODEC_QA_RESULT \(succeeded) \(reason ?? "success")")
        return succeeded
    }
}
