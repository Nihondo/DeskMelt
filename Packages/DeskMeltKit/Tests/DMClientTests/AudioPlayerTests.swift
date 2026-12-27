@preconcurrency import AVFAudio
import DMAudio
import DMAudioObjC
import DMProtocol
import DMTransport
import Foundation
import Testing
@testable import DMClient

/// The client's audio engine and players while the app may not play (I-69). The engines render offline, so no output device
/// is used and nothing is heard.
@Suite struct AudioPlayerTests {
    private static func offlineEngine() -> AVAudioEngine {
        let engine = AVAudioEngine()
        let format = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 2)!
        try! engine.enableManualRenderingMode(.offline, format: format, maximumFrameCount: 4096)
        return engine
    }

    private func makeOutput() -> AudioOutput { AudioOutput(makeEngine: Self.offlineEngine) }

    /// Silence in packets as a server sends them.
    private func packets(_ count: Int, encoder: AudioEncoder) throws -> [AudioPacket] {
        let frames = encoder.format.framesPerPacket * count
        let buffer = try #require(AVAudioPCMBuffer(pcmFormat: encoder.pcmFormat, frameCapacity: AVAudioFrameCount(frames)))
        buffer.frameLength = AVAudioFrameCount(frames)
        return try encoder.encode(buffer, captureTime: HostClock.now()).enumerated().map { index, packet in
            AudioPacket(sequence: UInt32(index), captureTime: packet.captureTime, sendTime: packet.captureTime,
                        codec: encoder.format.codec, frameCount: UInt16(packet.frameCount), data: packet.data)
        }
    }

    private func startedPlayer(_ output: AudioOutput) throws -> (HostAudioPlayer, AudioEncoder) {
        let encoder = try AudioEncoder(preferred: .pcm16)
        let player = HostAudioPlayer(output: output)
        player.start(encoder.format)
        return (player, encoder)
    }

    /// The crash of I-69: `play()` raises an Objective-C exception that Swift cannot catch.
    /// A node without an engine raises one everywhere; an engine that lost its IO cannot be made in a test.
    @Test func anExceptionOfPlayIsCaught() {
        var reason: NSString?
        #expect(!DMAudioPlayerNodeTryPlay(AVAudioPlayerNode(), &reason))
        #expect(reason != nil)
    }

    @Test func playsInTheForeground() throws {
        let output = makeOutput()
        let (player, encoder) = try startedPlayer(output)
        try packets(4, encoder: encoder).forEach(player.handle)
        #expect(player.scheduledFrames == 4 * encoder.format.framesPerPacket)
        #expect(output.isEngineRunning)
        #expect(player.currentNode?.isPlaying == true)
        player.stop()
        #expect(player.currentNode == nil)
        #expect(!output.isEngineRunning)
    }

    @Test(arguments: [true, false]) func dropsPacketsWhileSuspendedAndPlaysAgain(inBackground: Bool) throws {
        let output = makeOutput()
        let suspend: (Bool) -> Void = { inBackground ? output.setInBackground($0) : output.setInterrupted($0) }
        let (player, encoder) = try startedPlayer(output)
        try packets(4, encoder: encoder).forEach(player.handle)
        #expect(player.scheduledFrames > 0)

        suspend(true)
        #expect(output.isSuspended)
        try packets(4, encoder: encoder).forEach(player.handle)
        #expect(!output.isEngineRunning)
        #expect(player.scheduledFrames == 0)
        #expect(player.stats == nil)
        let node = try #require(player.currentNode)
        #expect(!output.play(node))

        suspend(false)
        #expect(output.isEngineRunning)
        try packets(4, encoder: encoder).forEach(player.handle)
        #expect(player.scheduledFrames == 4 * encoder.format.framesPerPacket)
        #expect(player.currentNode?.isPlaying == true)
        player.stop()
    }

    /// A server that starts its sound while the app is in the background: heard after the return.
    @Test func soundStartedInTheBackgroundPlaysAfterTheReturn() throws {
        let output = makeOutput()
        output.setInBackground(true)
        let (player, encoder) = try startedPlayer(output)
        let node = try #require(player.currentNode)
        #expect(output.isAttached(node))
        #expect(!output.isEngineRunning)
        output.setInBackground(false)
        #expect(output.isEngineRunning)
        try packets(4, encoder: encoder).forEach(player.handle)
        #expect(player.scheduledFrames > 0)
        #expect(node.isPlaying)
        player.stop()
    }

    @Test func returningToTheForegroundEndsAnInterruption() {
        let output = makeOutput()
        output.setInterrupted(true)
        output.setInBackground(true)
        output.setInterrupted(false)
        #expect(output.isSuspended)
        output.setInterrupted(true)
        output.setInBackground(false)
        #expect(!output.isSuspended)
    }

    /// The system's audio server restarted: every player gets a node of the new engine.
    @Test func replacedEngineGetsNewNodes() throws {
        let output = makeOutput()
        let started = try (0..<2).map { _ in try startedPlayer(output) }
        let old = try started.map { try #require($0.0.currentNode) }
        output.replaceEngine()
        #expect(old.allSatisfy { !output.isAttached($0) })
        for ((player, encoder), oldNode) in zip(started, old) {
            let node = try #require(player.currentNode)
            #expect(node !== oldNode)
            #expect(output.isAttached(node))
            try packets(4, encoder: encoder).forEach(player.handle)
            #expect(player.scheduledFrames > 0)
            #expect(node.isPlaying)
            #expect(!output.play(oldNode))
        }
        started.forEach { $0.0.stop() }
        #expect(started.allSatisfy { $0.0.currentNode == nil })
        #expect(!output.isEngineRunning)
    }
}
