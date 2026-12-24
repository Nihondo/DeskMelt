@preconcurrency import CoreMedia
@preconcurrency import CoreVideo
import DMProtocol
import Foundation
import Synchronization
import Testing
@preconcurrency import VideoToolbox
@testable import DMVideo

/// What Windows servers' encoders really send (TEST-EXPANSION Phase 1b): `Tests/Fixtures/video-windows/*.frames` are the
/// first frames of a stream as they came over the wire (`u32 length | VideoPacket payload`), recorded from a Key Probe
/// window by `scripts/live/record_video_fixture.py`, and `cases.json` says each one's codec and picture size (the size the
/// server reported). Each goes the client's way, `FrameCodec.decode` → `VideoDecoder` → VideoToolbox, and must decode
/// every frame at that size: the window's size, the SPS cropping applied (W-115 pads the HD Graphics 520's H.264 picture
/// to multiples of 4 and crops it back; HEVC codes 16-pixel blocks and crops too). `dm-core/tests/video_fixtures.rs`
/// reads the same files.
@Suite struct WindowsEncoderFixtureTests {
    struct Case: Decodable, CustomTestStringConvertible, Sendable {
        let file: String
        let codec: String
        let width: Int
        let height: Int
        let frames: Int
        var testDescription: String { file }
    }

    static let directory = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent()
        .appending(path: "Fixtures/video-windows")

    static func cases() throws -> [Case] {
        struct File: Decodable { let cases: [Case] }
        return try JSONDecoder().decode(File.self, from: Data(contentsOf: directory.appending(path: "cases.json"))).cases
    }

    /// The fixture's frames, as the client gets them off the wire.
    static func packets(_ data: Data) throws -> [VideoPacket] {
        var packets: [VideoPacket] = []
        var index = data.startIndex
        while index < data.endIndex {
            let length = Int(data[index..<index + 4].reduce(UInt32(0)) { $0 << 8 | UInt32($1) })
            let payload = data[index + 4..<index + 4 + length]
            guard case .video(let packet) = try FrameCodec.decode(kind: 2, payload: Data(payload)) else {
                Issue.record("a frame that is not video")
                return packets
            }
            packets.append(packet)
            index += 4 + length
        }
        return packets
    }

    /// Decodes the packets in order: (frames that came out, the size VideoToolbox shows them at, the format's size, each
    /// frame's status from VideoToolbox).
    static func decode(_ packets: [VideoPacket]) throws
        -> (decoded: Int, shown: CGSize?, format: CMVideoDimensions?, statuses: [OSStatus]) {
        let decoder = VideoDecoder()
        let decoded = Mutex(0)
        let statuses = Mutex<[OSStatus]>([])
        let shown = Mutex<CGSize?>(nil)
        var session: VTDecompressionSession?
        for packet in packets {
            let sampleBuffer = try decoder.sampleBuffer(for: packet)
            let format = try #require(CMSampleBufferGetFormatDescription(sampleBuffer))
            // A Windows server's HEVC stream sends a second key frame with other parameter sets soon after the first (the
            // tier and level change). A display layer takes a new format by itself; a decompression session may not.
            if let current = session, !VTDecompressionSessionCanAcceptFormatDescription(current, formatDescription: format) {
                VTDecompressionSessionWaitForAsynchronousFrames(current)
                VTDecompressionSessionInvalidate(current)
                session = nil
            }
            if session == nil {
                VTDecompressionSessionCreate(allocator: nil, formatDescription: format, decoderSpecification: nil,
                                             imageBufferAttributes: nil, outputCallback: nil, decompressionSessionOut: &session)
            }
            let decompression = try #require(session)
            let submitted = VTDecompressionSessionDecodeFrame(decompression, sampleBuffer: sampleBuffer, flags: [], infoFlagsOut: nil) {
                status, _, imageBuffer, _, _ in
                statuses.withLock { $0.append(imageBuffer == nil && status == noErr ? -1 : status) }
                guard status == noErr, let imageBuffer else { return }
                decoded.withLock { $0 += 1 }
                // What a display layer shows: the clean aperture (the SPS cropping), not the coded picture.
                shown.withLock { $0 = CVImageBufferGetCleanRect(imageBuffer).size }
            }
            // A frame refused at once never reaches the callback.
            if submitted != noErr { statuses.withLock { $0.append(submitted) } }
        }
        if let session {
            VTDecompressionSessionWaitForAsynchronousFrames(session)
            VTDecompressionSessionInvalidate(session)
        }
        return (decoded.withLock { $0 }, shown.withLock { $0 }, decoder.dimensions, statuses.withLock { $0 })
    }

    @Test func thereAreFixturesOfBothCodecs() throws {
        let cases = try Self.cases()
        #expect(Set(cases.map(\.codec)) == ["h264", "hevc"])
        #expect(cases.contains { $0.width % 4 != 0 || $0.height % 4 != 0 }, "a size that is not a multiple of 4 (W-115)")
    }

    @Test(arguments: try cases())
    func decodesAtTheWindowsSize(_ fixture: Case) throws {
        let packets = try Self.packets(Data(contentsOf: Self.directory.appending(path: fixture.file)))
        #expect(packets.count == fixture.frames)
        #expect(packets.first?.isKeyFrame == true)
        #expect(packets.allSatisfy { $0.codec == (fixture.codec == "hevc" ? .hevc : .h264) })
        let result = try Self.decode(packets)
        #expect(result.decoded == fixture.frames, "statuses \(result.statuses)")
        #expect(result.format.map { Int($0.width) } == fixture.width)
        #expect(result.format.map { Int($0.height) } == fixture.height)
        #expect(result.shown == CGSize(width: fixture.width, height: fixture.height))
    }

    /// The check has teeth: the same frames without their key frame's slices decode to nothing.
    @Test(arguments: try cases().prefix(1))
    func aBrokenKeyFrameDoesNotDecode(_ fixture: Case) throws {
        var packets = try Self.packets(Data(contentsOf: Self.directory.appending(path: fixture.file)))
        packets[0].data = Data(repeating: 0xFF, count: packets[0].data.count)
        #expect(try Self.decode(packets).decoded < fixture.frames)
    }
}
