import CoreGraphics
import Foundation
import DMInput
import Testing
@testable import DMProtocol

@Suite struct FrameCodecTests {
    /// Splits an encoded frame back into header and payload, as the connection does.
    private func roundTrip(_ message: WireMessage) throws -> WireMessage {
        let frame = try FrameCodec.encode(message)
        let header = try FrameCodec.parseHeader(frame.prefix(FrameCodec.headerSize))
        let payload = frame.dropFirst(FrameCodec.headerSize)
        #expect(payload.count == header.length)
        return try FrameCodec.decode(kind: header.kind, payload: Data(payload))
    }

    @Test(arguments: ProtocolSamples.control.map(\.message))
    func controlMessageRoundTrip(_ message: ControlMessage) throws {
        #expect(try roundTrip(.control(message)) == .control(message))
    }

    @Test(arguments: ProtocolSamples.video.map(\.packet))
    func videoPacketRoundTrip(_ packet: VideoPacket) throws {
        #expect(try roundTrip(.video(packet)) == .video(packet))
    }

    @Test(arguments: ProtocolSamples.file.map(\.packet))
    func filePacketRoundTrip(_ packet: FilePacket) throws {
        #expect(try roundTrip(.file(packet)) == .file(packet))
    }

    @Test(arguments: ProtocolSamples.audio.map(\.packet))
    func audioPacketRoundTrip(_ packet: AudioPacket) throws {
        #expect(try roundTrip(.audio(packet)) == .audio(packet))
    }

    @Test(arguments: ProtocolSamples.gamepad.map(\.packet))
    func gamepadPacketRoundTrip(_ packet: GamepadPacket) throws {
        #expect(try roundTrip(.gamepad(packet)) == .gamepad(packet))
    }

    @Test func gamepadPacketsHaveAFixedLengthAndIgnoreWhatFollows() throws {
        let packet = ProtocolSamples.gamepad[0].packet
        let payload = Data(try FrameCodec.encode(.gamepad(packet)).dropFirst(FrameCodec.headerSize))
        #expect(payload.count == GamepadPacket.encodedSize)
        #expect(try FrameCodec.decode(kind: 5, payload: payload + Data([1, 2, 3])) == .gamepad(packet))
        #expect(throws: FrameCodecError.truncated) {
            try FrameCodec.decode(kind: 5, payload: Data(payload.dropLast()))
        }
    }

    @Test func gamepadValuesKeepTheStateWithinTheRange() {
        let state = GamepadState(buttons: [.a, .leftStickButton], leftTrigger: 1, rightTrigger: 0.5,
                                 leftStick: GamepadStick(x: -1, y: 1), rightStick: GamepadStick(x: 0.25, y: 0))
        let values = GamepadPacket.Values(state)
        #expect(values.buttons == GamepadButtons([.a, .leftStickButton]).rawValue)
        #expect(values.leftTrigger == .max)
        #expect(values.leftStickX == -32767)
        #expect(values.leftStickY == 32767)
        #expect(values.state.buttons == state.buttons)
        #expect(abs(values.state.rightTrigger - 0.5) < 0.001)
        #expect(abs(values.state.rightStick.x - 0.25) < 0.001)
        // Out of range and not-a-number values do not trap.
        let wild = GamepadPacket.Values(GamepadState(leftTrigger: 7, rightTrigger: -.infinity,
                                                     leftStick: GamepadStick(x: .nan, y: -9)))
        #expect(wild == GamepadPacket.Values(leftTrigger: .max, leftStickY: -32767))
        #expect(GamepadPacket.Values(.neutral) == .neutral)
    }

    @Test func rejectsUnknownKind() {
        #expect(throws: FrameCodecError.unknownKind(9)) {
            try FrameCodec.parseHeader(Data([0, 0, 0, 1, 9]))
        }
    }

    @Test func rejectsOversizedPayload() {
        #expect(throws: FrameCodecError.payloadTooLarge(Int(UInt32.max))) {
            try FrameCodec.parseHeader(Data([0xFF, 0xFF, 0xFF, 0xFF, 1]))
        }
    }

    @Test func rejectsTruncatedVideoPacket() throws {
        let packet = VideoPacket(streamID: 1, frameSequence: 1, captureTime: 1, codec: .hevc, isKeyFrame: true,
                                 nalUnitHeaderLength: 4, parameterSets: [Data(repeating: 1, count: 10)], data: Data())
        let payload = try FrameCodec.encode(.video(packet)).dropFirst(FrameCodec.headerSize)
        #expect(throws: FrameCodecError.truncated) {
            try FrameCodec.decode(kind: 2, payload: Data(payload.prefix(25)))
        }
    }

    @Test func rejectsUnknownCodec() throws {
        var payload = try FrameCodec.encode(.video(VideoPacket(
            streamID: 1, frameSequence: 1, captureTime: 1, codec: .hevc, isKeyFrame: false,
            nalUnitHeaderLength: 4, parameterSets: [], data: Data())))
            .dropFirst(FrameCodec.headerSize)
        payload[payload.startIndex + 16] = 0x7F
        #expect(throws: FrameCodecError.invalidCodec(0x7F)) {
            try FrameCodec.decode(kind: 2, payload: Data(payload))
        }
    }
}

@Suite struct WindowInfoTests {
    @Test func minimizedStateIsOptionalAndRoundTrips() throws {
        var window = WindowInfo(windowID: 42, processID: 1, bundleID: nil, appName: "A", title: "", frame: .zero)
        let legacy = try JSONEncoder().encode(window)
        #expect(!String(decoding: legacy, as: UTF8.self).contains("isMinimized"))
        #expect(try JSONDecoder().decode(WindowInfo.self, from: legacy).isMinimized == nil)
        for state in [true, false] {
            window.isMinimized = state
            #expect(try JSONDecoder().decode(WindowInfo.self, from: JSONEncoder().encode(window)).isMinimized == state)
        }
    }

    @Test func displaysAreMarked() {
        let window = WindowInfo(windowID: 42, processID: 1, bundleID: nil, appName: "A", title: "", frame: .zero)
        let display = WindowInfo(windowID: WindowInfo.displayWindowID(index: 1), processID: 0, bundleID: nil,
                                 appName: "Entire Screen", title: "", frame: .zero, displayID: 1)
        #expect(!window.isDisplay)
        #expect(display.isDisplay)
    }

    @Test func displayWindowIDsAreDistinctAndHigh() {
        #expect(WindowInfo.displayWindowID(index: 0) == UInt32.max)
        #expect(WindowInfo.displayWindowID(index: 1) == UInt32.max - 1)
    }

    /// A window encoded without the field (as before protocol 9) decodes as a window.
    @Test func missingDisplayIDDecodesAsWindow() throws {
        let window = WindowInfo(windowID: 42, processID: 1, bundleID: nil, appName: "A", title: "", frame: .zero)
        let json = try JSONEncoder().encode(window)
        #expect(!String(decoding: json, as: UTF8.self).contains("displayID"))
        #expect(try JSONDecoder().decode(WindowInfo.self, from: json).displayID == nil)
    }
}

@Suite struct RGBColorTests {
    @Test func videoRangeSamplesConvert() {
        // Black, white and mid gray of BT.709 video range.
        #expect(RGBColor(videoRangeY: 16, cb: 128, cr: 128) == RGBColor(red: 0, green: 0, blue: 0))
        #expect(RGBColor(videoRangeY: 235, cb: 128, cr: 128) == RGBColor(red: 1, green: 1, blue: 1))
        let red = RGBColor(videoRangeY: 63, cb: 102, cr: 240)
        #expect(red.red > 0.95 && red.green < 0.05 && red.blue < 0.05)
    }

    @Test func smallDifferencesDoNotCount() {
        let gray = RGBColor(red: 0.5, green: 0.5, blue: 0.5)
        #expect(!gray.differs(from: RGBColor(red: 0.51, green: 0.5, blue: 0.49)))
        #expect(gray.differs(from: RGBColor(red: 0.6, green: 0.5, blue: 0.5)))
    }
}

