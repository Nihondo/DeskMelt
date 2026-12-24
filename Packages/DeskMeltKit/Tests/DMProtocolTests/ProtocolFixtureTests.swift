import Foundation
import Testing
@testable import DMProtocol

/// Golden files for implementations in other languages (the Windows server reads them in
/// `Apps/DeskMeltRust/crates/dm-protocol/tests/golden.rs`). After changing the protocol or `ProtocolSamples`, rewrite them:
/// `DM_UPDATE_FIXTURES=1 swift test --filter ProtocolFixtureTests`, then update the Rust side until its tests pass.
@Suite struct ProtocolFixtureTests {
    static let directory = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent()
        .appending(path: "Fixtures/protocol")
    static let isUpdating = ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1"

    /// Sorted keys so that the files only change with the protocol; the order of keys does not matter on the wire.
    static func json(_ message: ControlMessage) throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .prettyPrinted, .withoutEscapingSlashes]
        return try encoder.encode(message) + Data("\n".utf8)
    }

    /// Whole frames (header and payload) as lowercase hex, 32 bytes per line.
    static func hex(_ frame: Data) -> Data {
        let bytes = Array(frame)
        let lines = stride(from: 0, to: bytes.count, by: 32).map { start in
            bytes[start..<min(start + 32, bytes.count)].map { String(format: "%02x", $0) }.joined()
        }
        return Data((lines.joined(separator: "\n") + "\n").utf8)
    }

    static func binaryFrames() throws -> [(name: String, frame: Data)] {
        try ProtocolSamples.video.map { ($0.name, try FrameCodec.encode(.video($0.packet))) }
            + ProtocolSamples.audio.map { ($0.name, try FrameCodec.encode(.audio($0.packet))) }
            + ProtocolSamples.file.map { ($0.name, try FrameCodec.encode(.file($0.packet))) }
            + ProtocolSamples.gamepad.map { ($0.name, try FrameCodec.encode(.gamepad($0.packet))) }
    }

    /// Compares `data` with the fixture at `path`, or writes it when updating.
    private func check(_ data: Data, at path: String) throws -> Data {
        let url = Self.directory.appending(path: path)
        if Self.isUpdating {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: url)
        }
        let fixture = try Data(contentsOf: url)
        #expect(fixture == data, "\(path) is out of date: run with DM_UPDATE_FIXTURES=1 and update the Windows server")
        return fixture
    }

    @Test(arguments: ProtocolSamples.control.map(\.name))
    func controlMessage(_ name: String) throws {
        let message = try #require(ProtocolSamples.control.first { $0.name == name }).message
        let fixture = try check(try Self.json(message), at: "control/\(name).json")
        #expect(try JSONDecoder().decode(ControlMessage.self, from: fixture) == message)
    }

    @Test func binaryPackets() throws {
        for (name, frame) in try Self.binaryFrames() {
            _ = try check(Self.hex(frame), at: "binary/\(name).hex")
        }
    }

    @Test func closeBoundsRemainOptionalWithFutureWindowFields() throws {
        let window = WindowInfo(windowID: 1, processID: 2, bundleID: nil, appName: "Notepad", title: "Note",
            frame: CGRect(x: 0, y: 0, width: 800, height: 500), closeButtonBounds: CGRect(x: 754, y: 0, width: 46, height: 30))
        var object = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(window)) as? [String: Any])
        object["futureWindowField"] = true
        #expect(try JSONDecoder().decode(WindowInfo.self, from: JSONSerialization.data(withJSONObject: object)) == window)
        object.removeValue(forKey: "closeButtonBounds")
        let legacy = try JSONDecoder().decode(WindowInfo.self, from: JSONSerialization.data(withJSONObject: object))
        #expect(legacy.closeButtonBounds == nil)
        #expect(legacy.windowID == window.windowID)
    }

    @Test func namesAreUnique() {
        let names = ProtocolSamples.control.map(\.name) + ProtocolSamples.video.map(\.name) + ProtocolSamples.audio.map(\.name)
            + ProtocolSamples.file.map(\.name) + ProtocolSamples.gamepad.map(\.name)
        #expect(Set(names).count == names.count)
    }

    /// Fixtures without a sample would keep being tested on the Rust side only. Skipped while the other tests write.
    @Test(.disabled(if: isUpdating)) func noStaleFixtures() throws {
        let files = { (folder: String) throws -> Set<String> in
            Set(try FileManager.default.contentsOfDirectory(atPath: Self.directory.appending(path: folder).path))
        }
        #expect(try files("control") == Set(ProtocolSamples.control.map { "\($0.name).json" }))
        #expect(try files("binary") == Set(try Self.binaryFrames().map { "\($0.name).hex" }))
    }
}
